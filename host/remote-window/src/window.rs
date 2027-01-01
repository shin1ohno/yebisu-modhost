//! A window of the app: GPUI paints into it and hears from it, the client
//! shows it.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::Instant,
};

use futures::channel::oneshot;
use gpui::{
    AnyWindowHandle, Bounds, Capslock, DispatchEventResult, FrameNote, GpuSpecs, KeyContext,
    Keystroke, Modifiers, MouseButton, Pixels, PlatformAtlas, PlatformDisplay, PlatformInput,
    PlatformInputHandler, PlatformWindow, Point, PromptButton, PromptLevel, RequestFrameOptions,
    Size, TextInputStateChange, WindowAppearance, WindowBackgroundAppearance, WindowBounds,
    WindowControlArea, WindowKind, WindowParams, WindowVisibility, px, size,
};
use yebisu_scene_wire::{HostControl, Notes, Scene, limits::MAX_WINDOW_SIDE};

use crate::{
    atlas::RemoteAtlas,
    convert::{Canvas, Converter},
    input::nowhere,
    keymap, notes,
    outbox::Shot,
    shared::{LastFrame, Shared},
};

type Callback<T> = RefCell<Option<Box<T>>>;

/// What GPUI wants to hear.
#[derive(Default)]
struct Callbacks {
    frame: Callback<dyn FnMut(RequestFrameOptions)>,
    input: Callback<dyn FnMut(PlatformInput) -> DispatchEventResult>,
    active: Callback<dyn FnMut(bool)>,
    visible: Callback<dyn FnMut(WindowVisibility)>,
    hovered: Callback<dyn FnMut(bool)>,
    resize: Callback<dyn FnMut(Size<Pixels>, f32)>,
    appearance: Callback<dyn FnMut()>,
    close: RefCell<Option<Box<dyn FnOnce()>>>,
}

/// Calls without holding the place, so the callback may set another.
fn call<T: ?Sized, R>(callback: &Callback<T>, run: impl FnOnce(&mut T) -> R) -> Option<R> {
    let mut own = callback.borrow_mut().take()?;
    let result = run(&mut own);
    callback.borrow_mut().get_or_insert(own);
    Some(result)
}

pub(crate) struct Inner {
    pub id: u32,
    pub handle: AnyWindowHandle,
    pub shared: Rc<Shared>,
    /// As large as the client; other windows keep their own size.
    pub fills: bool,
    /// What the client was told: whether this is the main window.
    pub announced: Cell<Option<bool>>,
    /// Nothing covers it. That does not mean that someone looks.
    pub visible: Cell<bool>,
    /// A client has it on its screen now: only then a picture leaves.
    pub watched: Cell<bool>,
    pub active: Cell<bool>,
    hovered: Cell<bool>,

    pub pointer: Cell<Point<Pixels>>,
    pub pressed: Cell<Option<MouseButton>>,
    /// Something took a long press, and hears of its end.
    pub long_press: Cell<Option<Point<Pixels>>>,
    pub modifiers: Cell<Modifiers>,
    pub held: RefCell<Vec<Keystroke>>,
    /// The client's input method is in the middle of a word.
    pub composing: Cell<bool>,
    pub accepts_text: Cell<bool>,
    pub in_terminal: Cell<bool>,

    /// GPUI asked for a picture.
    pub dirty: Cell<bool>,
    /// The client needs one even if nothing changed.
    owed: Cell<bool>,
    /// Pixels are missing: GPUI must not reuse what it has.
    incomplete: Cell<bool>,
    pub after_fling: Cell<bool>,
    pub last_frame: LastFrame,

    bounds: Cell<Bounds<Pixels>>,
    title: RefCell<String>,
    atlas: Arc<RemoteAtlas>,
    converter: RefCell<Converter>,
    next_notes: RefCell<Notes>,
    painted: RefCell<Option<Scene>>,
    /// Of the last picture.
    pub notes: RefCell<Arc<Notes>>,
    input_handler: RefCell<Option<PlatformInputHandler>>,
    callbacks: Callbacks,
}

impl Inner {
    fn canvas(&self) -> Canvas {
        let viewport = self.shared.viewport();
        let (width, height) = if self.fills {
            (viewport.width, viewport.height)
        } else {
            let size = self.bounds.get().size;
            let side = |side: Pixels| {
                let pixels = (f32::from(side) * viewport.scale).round();
                pixels.clamp(1.0, f32::from(MAX_WINDOW_SIDE)) as u16
            };
            (side(size.width), side(size.height))
        };
        Canvas {
            window: self.id,
            width,
            height,
            scale: viewport.scale,
        }
    }

    pub fn dispatch(&self, event: PlatformInput) -> DispatchEventResult {
        call(&self.callbacks.input, |input| input(event)).unwrap_or_default()
    }

    /// The text field with the keyboard, if there is one.
    pub fn with_input_handler<R>(
        &self,
        run: impl FnOnce(&mut PlatformInputHandler) -> R,
    ) -> Option<R> {
        let mut handler = self.input_handler.borrow_mut().take()?;
        let result = run(&mut handler);
        self.input_handler.borrow_mut().get_or_insert(handler);
        Some(result)
    }

    pub fn set_visible(&self, visible: bool) {
        if self.visible.replace(visible) != visible {
            let state = if visible {
                WindowVisibility::Visible
            } else {
                WindowVisibility::Hidden
            };
            call(&self.callbacks.visible, |callback| callback(state));
            if visible {
                self.want_picture();
            }
        }
    }

    pub fn set_watched(&self, watched: bool) {
        if self.watched.replace(watched) != watched && watched {
            self.want_picture();
        }
    }

    pub fn set_active(&self, active: bool) {
        if self.active.replace(active) != active {
            call(&self.callbacks.active, |callback| callback(active));
        }
    }

    pub fn set_hovered(&self, hovered: bool) {
        if self.hovered.replace(hovered) != hovered {
            call(&self.callbacks.hovered, |callback| callback(hovered));
        }
    }

    pub fn appearance_changed(&self) {
        call(&self.callbacks.appearance, |callback| callback());
    }

    /// Takes the client's size, and in any case its scale.
    pub fn fit(&self) {
        if self.fills {
            self.bounds.set(Bounds {
                origin: Point::default(),
                size: self.shared.size(),
            });
        }
        let pointer = self.pointer.get();
        let size = self.bounds.get().size;
        if pointer.x > size.width || pointer.y > size.height {
            self.pointer.set(nowhere());
        }
        let scale = self.shared.viewport().scale;
        call(&self.callbacks.resize, |callback| callback(size, scale));
        self.want_picture();
    }

    /// Asks for a picture although nothing may have changed.
    pub fn want_picture(&self) {
        self.owed.set(true);
        self.dirty.set(true);
        self.shared.wake();
    }

    /// Tells the client of the window, or of a new title or place.
    pub fn announce(&self, main: bool) {
        if self.announced.replace(Some(main)) == Some(main) {
            return;
        }
        if main {
            let outbox = &self.shared.link.outbox;
            outbox.set_main(self.shared.link_id(), self.id);
        }
        self.shared.post(HostControl::Window {
            win: self.id,
            title: self.title.borrow().clone(),
            main,
        });
    }

    /// Lets GPUI paint, and sends the picture with what is under it. Where
    /// nobody looks, the views are only brought up to date: a picture that is
    /// owed stays owed.
    pub fn paint(&self) {
        self.last_frame.set(Some(Instant::now()));
        self.dirty.set(false);
        let watched = self.watched.get();
        let options = RequestFrameOptions {
            require_presentation: watched && self.owed.replace(false),
            force_render: self.incomplete.replace(false),
            ..RequestFrameOptions::default()
        };
        call(&self.callbacks.frame, |callback| callback(options));
        self.send();
    }

    /// The caret is asked for after the frame: GPUI answers only outside of
    /// its own updates.
    fn send(&self) {
        let Some(scene) = self.painted.take() else {
            return;
        };
        let canvas = self.canvas();
        let mut notes = self.next_notes.take();
        let accepts_text = self.accepts_text.get();
        notes.accepts_text = accepts_text;
        if accepts_text {
            let caret = self.with_input_handler(PlatformInputHandler::ime_candidate_bounds);
            notes.caret = caret.flatten().map(|caret| notes::caret(caret, canvas));
        }
        let notes = Arc::new(notes);
        *self.notes.borrow_mut() = notes.clone();
        let shot = Shot {
            scene: Arc::new(scene),
            notes,
            after_fling: self.after_fling.replace(false),
        };
        self.shared.show(shot);
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(close) = self.callbacks.close.take() {
            close();
        }
        self.shared.closed(self.id);
    }
}

pub(crate) struct RemoteWindow(Rc<Inner>);

impl RemoteWindow {
    pub fn open(
        shared: Rc<Shared>,
        handle: AnyWindowHandle,
        params: &WindowParams,
    ) -> anyhow::Result<Self> {
        let fills = match params.kind {
            WindowKind::Normal => true,
            // GPUI then paints these inside the window they belong to.
            WindowKind::AnchoredPopup(_) => {
                return Err(gpui::popup::PopupNotSupportedError.into());
            }
            _ => false,
        };
        let bounds = if fills {
            Bounds {
                origin: Point::default(),
                size: shared.size(),
            }
        } else {
            params.bounds
        };
        let inner = Rc::new(Inner {
            id: shared.next_window(),
            handle,
            fills,
            announced: Cell::default(),
            visible: Cell::default(),
            watched: Cell::default(),
            active: Cell::default(),
            hovered: Cell::default(),
            pointer: Cell::new(nowhere()),
            pressed: Cell::default(),
            long_press: Cell::default(),
            modifiers: Cell::default(),
            held: RefCell::default(),
            composing: Cell::default(),
            accepts_text: Cell::default(),
            in_terminal: Cell::default(),
            dirty: Cell::new(true),
            owed: Cell::new(true),
            incomplete: Cell::default(),
            after_fling: Cell::default(),
            last_frame: Cell::default(),
            bounds: Cell::new(bounds),
            title: RefCell::default(),
            atlas: Arc::default(),
            converter: RefCell::default(),
            next_notes: RefCell::default(),
            painted: RefCell::default(),
            notes: RefCell::default(),
            input_handler: RefCell::default(),
            callbacks: Callbacks::default(),
            shared: shared.clone(),
        });
        let title = params.titlebar.as_ref().and_then(|bar| bar.title.as_ref());
        if let Some(title) = title {
            *inner.title.borrow_mut() = title.to_string();
        }
        shared.opened(&inner);
        Ok(Self(inner))
    }
}

/// There is no window of the operating system behind it.
impl raw_window_handle::HasWindowHandle for RemoteWindow {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        Err(raw_window_handle::HandleError::NotSupported)
    }
}

impl raw_window_handle::HasDisplayHandle for RemoteWindow {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Err(raw_window_handle::HandleError::NotSupported)
    }
}

impl PlatformWindow for RemoteWindow {
    fn bounds(&self) -> Bounds<Pixels> {
        self.0.bounds.get()
    }

    fn is_maximized(&self) -> bool {
        false
    }

    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Windowed(self.bounds())
    }

    fn content_size(&self) -> Size<Pixels> {
        self.bounds().size
    }

    /// A window that fills the client cannot choose its size.
    fn resize(&mut self, new: Size<Pixels>) {
        if !self.0.fills {
            let least = size(px(1.0), px(1.0));
            let origin = self.0.bounds.get().origin;
            self.0.bounds.set(Bounds {
                origin,
                size: new.max(&least),
            });
            self.0.want_picture();
        }
    }

    fn scale_factor(&self) -> f32 {
        self.0.shared.viewport().scale
    }

    fn appearance(&self) -> WindowAppearance {
        self.0.shared.appearance()
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(self.0.shared.display())
    }

    fn mouse_position(&self) -> Point<Pixels> {
        self.0.pointer.get()
    }

    fn modifiers(&self) -> Modifiers {
        self.0.modifiers.get()
    }

    fn capslock(&self) -> Capslock {
        Capslock::default()
    }

    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        *self.0.input_handler.borrow_mut() = Some(input_handler);
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.0.input_handler.borrow_mut().take()
    }

    fn text_input_state_changed(&self, change: TextInputStateChange) {
        match change {
            TextInputStateChange::FocusGained => self.0.accepts_text.set(true),
            TextInputStateChange::FocusLost => self.0.accepts_text.set(false),
            _ => {}
        }
    }

    /// GPUI then paints the question itself.
    fn prompt(
        &self,
        _level: PromptLevel,
        _msg: &str,
        _detail: Option<&str>,
        _answers: &[PromptButton],
    ) -> Option<oneshot::Receiver<usize>> {
        None
    }

    fn activate(&self) {}

    fn is_active(&self) -> bool {
        self.0.active.get()
    }

    fn visibility(&self) -> WindowVisibility {
        if self.0.visible.get() {
            WindowVisibility::Visible
        } else {
            WindowVisibility::Hidden
        }
    }

    fn is_hovered(&self) -> bool {
        self.0.hovered.get()
    }

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        WindowBackgroundAppearance::Opaque
    }

    fn set_title(&mut self, title: &str) {
        if *self.0.title.borrow() == title {
            return;
        }
        title.clone_into(&mut self.0.title.borrow_mut());
        // One that lies below another is announced when it comes up again: to
        // name it now would bring it to the front at the client.
        if let Some(main) = self.0.announced.take()
            && self.0.visible.get()
        {
            self.0.announce(main);
        }
    }

    fn get_title(&self) -> String {
        self.0.title.borrow().clone()
    }

    fn set_background_appearance(&self, _background_appearance: WindowBackgroundAppearance) {}

    fn minimize(&self) {}

    fn zoom(&self) {}

    fn toggle_fullscreen(&self) {}

    fn is_fullscreen(&self) -> bool {
        false
    }

    fn frame_waker(&self) -> Option<Rc<dyn Fn()>> {
        let inner = Rc::downgrade(&self.0);
        Some(Rc::new(move || {
            if let Some(inner) = inner.upgrade() {
                inner.dirty.set(true);
                inner.shared.wake();
            }
        }))
    }

    fn schedule_frame(&self) {
        self.0.dirty.set(true);
        self.0.shared.wake();
    }

    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        *self.0.callbacks.frame.borrow_mut() = Some(callback);
    }

    fn on_input(&self, callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        *self.0.callbacks.input.borrow_mut() = Some(callback);
    }

    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        *self.0.callbacks.active.borrow_mut() = Some(callback);
    }

    fn on_visibility_change(&self, callback: Box<dyn FnMut(WindowVisibility)>) {
        *self.0.callbacks.visible.borrow_mut() = Some(callback);
    }

    fn on_hover_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        *self.0.callbacks.hovered.borrow_mut() = Some(callback);
    }

    fn on_resize(&self, callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        *self.0.callbacks.resize.borrow_mut() = Some(callback);
    }

    fn on_moved(&self, _callback: Box<dyn FnMut()>) {}

    fn on_display_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn on_should_close(&self, _callback: Box<dyn FnMut() -> bool>) {}

    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        *self.0.callbacks.close.borrow_mut() = Some(callback);
    }

    fn on_hit_test_window_control(&self, _callback: Box<dyn FnMut() -> Option<WindowControlArea>>) {
    }

    fn on_appearance_changed(&self, callback: Box<dyn FnMut()>) {
        *self.0.callbacks.appearance.borrow_mut() = Some(callback);
    }

    fn wants_frame_notes(&self) -> bool {
        true
    }

    fn frame_notes(&self, notes: &[FrameNote], focus: &[KeyContext]) {
        if self.0.watched.get() {
            *self.0.next_notes.borrow_mut() = notes::notes(notes, self.0.canvas());
        }
        let terminal = focus
            .iter()
            .any(|context| context.contains(keymap::TERMINAL));
        self.0.in_terminal.set(terminal);
    }

    /// A Mac's own apps know the Command key.
    fn keystroke_meant(
        &self,
        pressed: &Keystroke,
        focus: &[KeyContext],
        bound: &dyn Fn(&Keystroke, &[KeyContext]) -> usize,
    ) -> Option<Keystroke> {
        if cfg!(target_os = "macos") {
            return None;
        }
        keymap::meant(pressed, focus, bound)
    }

    fn draw(&self, scene: &gpui::Scene) {
        if !self.0.watched.get() {
            return;
        }
        let mut converter = self.0.converter.borrow_mut();
        let (scene, incomplete) = converter.convert(self.0.canvas(), scene, &self.0.atlas);
        if incomplete {
            self.0.incomplete.set(true);
            self.schedule_frame();
        }
        *self.0.painted.borrow_mut() = Some(scene);
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.0.atlas.clone()
    }

    /// Text is then painted as plain coverage, which any client can tint.
    fn is_subpixel_rendering_supported(&self) -> bool {
        false
    }

    fn update_ime_position(&self, _bounds: Bounds<Pixels>) {}

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        None
    }

    fn start_window_move(&self) {}

    fn show_window_menu(&self, _position: Point<Pixels>) {}
}
