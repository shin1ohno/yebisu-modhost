//! A finger, a trackpad and a keyboard, as GPUI's events.
//!
//! GPUI is made for a pointer that is always somewhere. A finger has none, so
//! the window keeps one for it: every touch first moves the pointer to its
//! place, and there it stays until the next touch. What appears on hover is
//! therefore there after a tap or a long press, and can be pressed next.

use std::rc::Rc;

use gpui::{
    Capslock, ClipboardItem, DispatchEventResult, KeyDownEvent, KeyUpEvent, Keystroke,
    LongPressEvent, Modifiers, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent,
    TouchEvent, TouchId, TouchPhase, point, px,
};
use yebisu_scene_wire::{
    Button, ClientControl, HostControl, Kinds, Mods, Phase, limits::MAX_POINT,
};

use crate::{
    debug::{Finger, FingerPhase},
    notes,
    shared::Shared,
    window::Inner,
};

/// A key's name is short; everything else is not a key.
const MAX_KEY_BYTES: usize = 32;

/// Where the pointer is when it is over nothing.
pub(crate) fn nowhere() -> Point<Pixels> {
    point(px(-1.0), px(-1.0))
}

fn place(x: f32, y: f32) -> Point<Pixels> {
    let inside = |value: f32| px(value.clamp(-MAX_POINT, MAX_POINT));
    point(inside(x), inside(y))
}

fn button(button: Button) -> MouseButton {
    match button {
        Button::Left => MouseButton::Left,
        Button::Right => MouseButton::Right,
        Button::Middle => MouseButton::Middle,
    }
}

fn modifiers(mods: Mods) -> Modifiers {
    Modifiers {
        control: mods.ctrl,
        alt: mods.alt,
        shift: mods.shift,
        platform: mods.cmd,
        function: mods.function,
    }
}

/// Input for the window it names; none when the window has closed.
pub(crate) fn control(shared: &Shared, control: ClientControl) {
    let on = |win: u32, run: &dyn Fn(&Inner)| {
        if let Some(window) = shared.window(win) {
            run(&window);
        }
    };
    match control {
        ClientControl::Press {
            win,
            x,
            y,
            button: which,
            clicks,
            mods,
        } => on(win, &|window| {
            window.modifiers.set(modifiers(mods));
            window.press(button(which), place(x, y), clicks.into());
        }),
        ClientControl::Release {
            win,
            x,
            y,
            button: which,
            clicks,
            mods,
        } => on(win, &|window| {
            window.modifiers.set(modifiers(mods));
            window.release(button(which), place(x, y), clicks.into());
        }),
        ClientControl::Move {
            win,
            x,
            y,
            button: which,
            mods,
        } => on(win, &|window| {
            window.modifiers.set(modifiers(mods));
            window.end_long_press();
            window.move_to(place(x, y), which.map(button));
        }),
        ClientControl::Leave { win } => on(win, &Inner::leave),
        ClientControl::Scroll {
            win,
            x,
            y,
            dx,
            dy,
            phase,
            mods,
        } => on(win, &|window| {
            window.modifiers.set(modifiers(mods));
            window.scroll(place(x, y), place(dx, dy), phase);
        }),
        ClientControl::LongPress { win, x, y } => {
            on(win, &|window| window.long_press(place(x, y)));
        }
        ClientControl::KeyDown {
            win,
            key,
            text,
            repeat,
            mods,
        } => on(win, &|window| {
            window.modifiers.set(modifiers(mods));
            window.key_down(&key, text.clone(), repeat);
        }),
        ClientControl::KeyUp { win, key, mods } => on(win, &|window| {
            window.modifiers.set(modifiers(mods));
            window.key_up(&key);
        }),
        ClientControl::Modifiers { win, mods } => {
            on(win, &|window| window.set_modifiers(modifiers(mods)));
        }
        ClientControl::Commit { win, text } => on(win, &|window| window.commit(&text)),
        ClientControl::Marked { win } => on(win, &|window| window.composing.set(true)),
        ClientControl::Unmark { win } => on(win, &|window| window.composing.set(false)),
        ClientControl::Paste { win, text } => {
            shared.link.requests.take_over(&text);
            on(win, &|window| window.paste(&text));
        }
        // Answered before they get here.
        ClientControl::Hello { .. }
        | ClientControl::Resize { .. }
        | ClientControl::Appearance { .. }
        | ClientControl::Clipboard { .. }
        | ClientControl::Browse { .. }
        | ClientControl::Fetch { .. }
        | ClientControl::Picked { .. }
        | ClientControl::NotifyOpen { .. }
        | ClientControl::Visible { .. }
        | ClientControl::Ping { .. }
        | ClientControl::Gallery { .. }
        | ClientControl::Unknown => {}
    }
}

/// A touch of a tool that leaves the gestures to GPUI.
pub(crate) fn finger(shared: &Rc<Shared>, finger: Finger) {
    let Some(window) = shared.window(finger.win) else {
        return;
    };
    let position = place(finger.x, finger.y);
    window.pointer.set(position);
    window.set_hovered(true);
    let phase = match finger.phase {
        FingerPhase::Down => TouchPhase::Started,
        FingerPhase::Moved => TouchPhase::Moved,
        FingerPhase::Up => TouchPhase::Ended,
        FingerPhase::Cancelled => TouchPhase::Cancelled,
    };
    window.dispatch(PlatformInput::Touch(TouchEvent {
        id: TouchId(finger.id),
        phase,
        position,
        predicted_position: None,
        force: None,
    }));
}

impl Inner {
    /// Handles an event and tells whether GPUI has to paint because of it.
    /// `None` when a picture was due already.
    fn dispatch_and_watch(&self, event: PlatformInput) -> (DispatchEventResult, Option<bool>) {
        let was_dirty = self.dirty.replace(false);
        let result = self.dispatch(event);
        let changed = self.dirty.get();
        self.dirty.set(changed || was_dirty);
        (result, (!was_dirty).then_some(changed))
    }

    pub(crate) fn move_to(&self, position: Point<Pixels>, pressed_button: Option<MouseButton>) {
        self.pointer.set(position);
        self.set_hovered(true);
        self.dispatch(PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button,
            modifiers: self.modifiers.get(),
        }));
    }

    /// Brings the pointer to where a finger touches.
    fn arrive(&self, position: Point<Pixels>) {
        self.end_long_press();
        if self.pointer.get() != position {
            self.move_to(position, self.pressed.get());
        }
    }

    /// The press meets the picture the finger saw: nothing that appears
    /// because the pointer arrived is there before the next picture.
    pub(crate) fn press(&self, button: MouseButton, position: Point<Pixels>, clicks: usize) {
        self.arrive(position);
        self.pressed.set(Some(button));
        self.dispatch(PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            modifiers: self.modifiers.get(),
            click_count: clicks,
            first_mouse: false,
        }));
    }

    pub(crate) fn release(&self, button: MouseButton, position: Point<Pixels>, clicks: usize) {
        self.settle();
        self.pointer.set(position);
        self.pressed.set(None);
        self.dispatch(PlatformInput::MouseUp(MouseUpEvent {
            button,
            position,
            modifiers: self.modifiers.get(),
            click_count: clicks,
        }));
    }

    /// Paints what the event before asked for. On a screen of its own the app
    /// has at least one picture between a press and its release; here both may
    /// arrive together.
    fn settle(&self) {
        if self.dirty.get() && self.watched.get() {
            self.paint();
        }
    }

    /// A pointer that left hovers nothing and holds nothing.
    pub(crate) fn leave(&self) {
        self.end_long_press();
        if let Some(button) = self.pressed.take() {
            // Outside, so nothing is clicked and what is dragged is let go.
            self.release(button, nowhere(), 1);
        }
        if self.pointer.get() != nowhere() {
            self.move_to(nowhere(), None);
            self.dispatch(PlatformInput::MouseExited(MouseExitEvent {
                position: nowhere(),
                pressed_button: None,
                modifiers: self.modifiers.get(),
            }));
        }
        self.set_hovered(false);
    }

    /// The client is gone or shows something else: nobody holds a button, a
    /// key or a composition any more.
    pub(crate) fn let_go(&self) {
        self.composing.set(false);
        for key in self.held.take() {
            self.dispatch(PlatformInput::KeyUp(KeyUpEvent { keystroke: key }));
        }
        self.set_modifiers(Modifiers::default());
        self.leave();
    }

    pub(crate) fn scroll(&self, position: Point<Pixels>, delta: Point<Pixels>, phase: Phase) {
        self.end_long_press();
        self.pointer.set(position);
        self.set_hovered(true);
        let touch_phase = match phase {
            Phase::Began => TouchPhase::Started,
            Phase::Moved | Phase::Momentum => TouchPhase::Moved,
            Phase::Ended => TouchPhase::Ended,
        };
        let fling = phase == Phase::Momentum;
        let room = fling
            .then(|| self.room_to_scroll(position, delta))
            .flatten();
        let event = PlatformInput::Scroll(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(delta),
            modifiers: self.modifiers.get(),
            touch_phase,
            ..ScrollEvent::default()
        });
        let (_, changed) = self.dispatch_and_watch(event);
        if !fling {
            return;
        }
        if room == Some(false) || changed == Some(false) {
            self.shared.post(HostControl::ScrollEdge { win: self.id });
        } else if room.is_none() {
            // Something that scrolls by its own rules: the picture will tell.
            self.after_fling.set(true);
        }
    }

    /// Whether something under the finger can move further that way; `None`
    /// when an element there handles scrolling itself.
    fn room_to_scroll(&self, at: Point<Pixels>, delta: Point<Pixels>) -> Option<bool> {
        let kinds = notes::kinds_at(&self.notes.borrow(), at, self.shared.viewport().scale);
        if kinds.has_any(Kinds::WHEEL) || !kinds.has_any(Kinds::SCROLL) {
            return None;
        }
        let zero = px(0.0);
        let ways = [
            (delta.y > zero, Kinds::MORE_ABOVE),
            (delta.y < zero, Kinds::MORE_BELOW),
            (delta.x > zero, Kinds::MORE_LEFT),
            (delta.x < zero, Kinds::MORE_RIGHT),
        ];
        let mut ways = ways.into_iter().filter(|(wanted, _)| *wanted);
        Some(ways.any(|(_, kind)| kinds.has_any(kind)))
    }

    /// What a right click or hovering for a while would do, whichever the
    /// place under the finger has. The pointer stays, so controls that only
    /// show on hover can be tapped afterwards.
    pub(crate) fn long_press(&self, position: Point<Pixels>) {
        self.end_long_press();
        self.move_to(position, None);
        let kinds = notes::kinds_at(&self.notes.borrow(), position, self.shared.viewport().scale);
        let has_menu = kinds.has_any(Kinds::MENU);
        if has_menu && self.right_click(position) {
            return;
        }
        let event = |phase| {
            PlatformInput::LongPress(LongPressEvent {
                phase,
                start_position: position,
                position,
            })
        };
        if self.dispatch(event(TouchPhase::Started)).default_prevented {
            // A tooltip, for example: it stays until the next touch.
            self.long_press.set(Some(position));
        } else if !has_menu {
            self.right_click(position);
        }
    }

    /// Whether anything came of it.
    fn right_click(&self, position: Point<Pixels>) -> bool {
        let modifiers = self.modifiers.get();
        let button = MouseButton::Right;
        let (_, pressed) = self.dispatch_and_watch(PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }));
        self.settle();
        let (_, released) = self.dispatch_and_watch(PlatformInput::MouseUp(MouseUpEvent {
            button,
            position,
            modifiers,
            click_count: 1,
        }));
        pressed.unwrap_or(true) || released.unwrap_or(true)
    }

    pub(crate) fn end_long_press(&self) {
        if let Some(position) = self.long_press.take() {
            self.dispatch(PlatformInput::LongPress(LongPressEvent {
                phase: TouchPhase::Ended,
                start_position: position,
                position,
            }));
        }
    }

    pub(crate) fn set_modifiers(&self, modifiers: Modifiers) {
        if self.modifiers.replace(modifiers) != modifiers {
            self.dispatch(PlatformInput::ModifiersChanged(ModifiersChangedEvent {
                modifiers,
                capslock: Capslock::default(),
            }));
        }
    }

    #[allow(clippy::needless_update)]
    fn keystroke(&self, key: &str, text: Option<String>) -> Option<Keystroke> {
        let known = !key.is_empty() && key.len() <= MAX_KEY_BYTES;
        known.then(|| Keystroke {
            modifiers: self.modifiers.get(),
            key: key.to_owned(),
            key_char: text.filter(|text| !text.is_empty()),
            // macOS has more fields.
            ..Keystroke::default()
        })
    }

    /// As the windows of a desktop do it: a key that nothing handled types its
    /// text. While the client composes, its input method does the typing. With
    /// Command a key has no text, as on a Mac: a terminal would type it.
    pub(crate) fn key_down(&self, key: &str, text: Option<String>, is_held: bool) {
        let text = text.filter(|_| !self.modifiers.get().platform);
        let Some(keystroke) = self.keystroke(key, text) else {
            return;
        };
        self.held.borrow_mut().retain(|held| held.key != key);
        self.held.borrow_mut().push(keystroke.clone());
        let text = keystroke.key_char.clone();
        let result = self.dispatch(PlatformInput::KeyDown(KeyDownEvent {
            keystroke,
            is_held,
            prefer_character_input: false,
        }));
        let modifiers = self.modifiers.get();
        let types = !modifiers.control && !modifiers.platform && !self.composing.get();
        if let Some(text) = text
            && result.propagate
            && types
        {
            self.type_text(&text);
        }
    }

    pub(crate) fn key_up(&self, key: &str) {
        self.held.borrow_mut().retain(|held| held.key != key);
        if let Some(keystroke) = self.keystroke(key, None) {
            self.dispatch(PlatformInput::KeyUp(KeyUpEvent { keystroke }));
        }
    }

    fn type_text(&self, text: &str) {
        self.with_input_handler(|handler| handler.replace_text_in_range(None, text));
    }

    /// Finished text of an input method. Where no text field has the keyboard
    /// a single character is a key: mods have shortcuts of one letter.
    pub(crate) fn commit(&self, text: &str) {
        self.composing.set(false);
        if self.accepts_text.get() {
            self.type_text(text);
            return;
        }
        let mut characters = text.chars();
        let (Some(character), None) = (characters.next(), characters.next()) else {
            return;
        };
        let modifiers = self.modifiers.get();
        let upper = character.is_uppercase();
        self.modifiers.set(Modifiers {
            shift: upper || modifiers.shift,
            ..modifiers
        });
        let key = match character {
            ' ' => "space".to_owned(),
            '\n' | '\r' => "enter".to_owned(),
            '\t' => "tab".to_owned(),
            character => character.to_lowercase().to_string(),
        };
        self.key_down(&key, Some(text.to_owned()), false);
        self.key_up(&key);
        self.modifiers.set(modifiers);
    }

    /// Several lines typed into a terminal would run, so there the terminal's
    /// own paste is used: the text is on the clipboard by now.
    pub(crate) fn paste(&self, text: &str) {
        self.composing.set(false);
        if self.in_terminal.get() {
            let before = self.modifiers.get();
            self.modifiers.set(Modifiers {
                control: cfg!(not(target_os = "macos")),
                shift: cfg!(not(target_os = "macos")),
                platform: cfg!(target_os = "macos"),
                ..Modifiers::default()
            });
            let keystroke = self.keystroke("v", None);
            let handled = keystroke.is_some_and(|keystroke| {
                let down = PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                });
                let handled = !self.dispatch(down).propagate;
                self.dispatch(PlatformInput::KeyUp(KeyUpEvent { keystroke }));
                handled
            });
            self.modifiers.set(before);
            if handled {
                return;
            }
        }
        let item = ClipboardItem::new_string(text.to_owned());
        self.with_input_handler(|handler| handler.paste(item));
    }
}
