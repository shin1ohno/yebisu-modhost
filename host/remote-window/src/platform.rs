//! The operating system's own headless platform, with everything a display
//! server and a desktop would do handed to the client: windows, input, the
//! clipboard, links, files, pickers and notifications. Executors, fonts and
//! files stay the system's.

use std::{
    cell::RefCell,
    ffi::OsString,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use futures::channel::oneshot;
use gpui::{
    Action, ActivityGuard, AnyWindowHandle, BackgroundExecutor, ClipboardItem, CursorStyle,
    ForegroundExecutor, Keymap, Menu, MenuItem, PathPromptOptions, Platform, PlatformDisplay,
    PlatformInfo, PlatformKeyboardLayout, PlatformKeyboardMapper, PlatformTextSystem,
    PlatformWindow, SystemNotification, SystemNotificationResponse, Task, ThermalState,
    WindowAppearance, WindowParams,
};
use yebisu_scene_wire::{HostControl, Pick};

use crate::{
    link::Link,
    requests,
    shared::{self, Shared},
    window::RemoteWindow,
};

/// macOS without a display never says that the app ends: that comes from its
/// application object, which only windows of the host have. Without it Herdr
/// would not save its documents.
const ENDS_SILENTLY: bool = cfg!(target_os = "macos");

pub(crate) struct RemotePlatform {
    /// Without a display.
    inner: Rc<dyn Platform>,
    shared: Rc<Shared>,
    /// What GPUI does at the end, where the system does not call it.
    on_quit: RefCell<Option<Box<dyn FnMut() -> bool>>>,
}

impl RemotePlatform {
    pub fn new(inner: Rc<dyn Platform>, link: Link) -> Self {
        let shared = Rc::new(Shared::new(link));
        shared.pickers.read_on(inner.background_executor());
        Self {
            inner,
            shared,
            on_quit: RefCell::default(),
        }
    }

    fn open(&self, path: &Path, reveal: bool) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let target = path.to_string_lossy().into_owned();
        self.shared.post(requests::open(target, reveal));
    }
}

impl Platform for RemotePlatform {
    fn platform_info(&self) -> PlatformInfo {
        self.inner.platform_info()
    }

    fn background_executor(&self) -> BackgroundExecutor {
        self.inner.background_executor()
    }

    fn foreground_executor(&self) -> ForegroundExecutor {
        self.inner.foreground_executor()
    }

    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        self.inner.text_system()
    }

    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        shared::run(
            self.shared.clone(),
            &self.foreground_executor(),
            self.background_executor(),
        );
        self.inner.run(on_finish_launching);
    }

    fn quit(&self) {
        if !ENDS_SILENTLY {
            return self.inner.quit();
        }
        let callback = self.on_quit.take();
        // Later, because GPUI is in the middle of an update now.
        let end = async move {
            if let Some(mut callback) = callback {
                callback();
            }
            std::process::exit(0);
        };
        self.foreground_executor().spawn(end).detach();
    }

    fn restart(&self, binary_path: Option<PathBuf>, arguments: Vec<OsString>) {
        self.inner.restart(binary_path, arguments);
    }

    fn activate(&self, _ignoring_other_apps: bool) {}

    fn hide(&self) {}

    fn hide_other_apps(&self) {}

    fn unhide_other_apps(&self) {}

    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        vec![self.shared.display()]
    }

    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(self.shared.display())
    }

    fn on_displays_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn active_window(&self) -> Option<AnyWindowHandle> {
        self.shared.active_window()
    }

    fn open_window(
        &self,
        handle: AnyWindowHandle,
        options: WindowParams,
    ) -> anyhow::Result<Box<dyn PlatformWindow>> {
        let window = RemoteWindow::open(self.shared.clone(), handle, &options)?;
        Ok(Box::new(window))
    }

    fn window_appearance(&self) -> WindowAppearance {
        self.shared.appearance()
    }

    fn open_url(&self, url: &str) {
        self.shared.post(requests::open(url.to_owned(), false));
    }

    fn on_open_urls(&self, callback: Box<dyn FnMut(Vec<String>)>) {
        self.inner.on_open_urls(callback);
    }

    fn register_url_scheme(&self, url: &str) -> Task<anyhow::Result<()>> {
        self.inner.register_url_scheme(url)
    }

    fn prompt_for_paths(
        &self,
        options: PathPromptOptions,
    ) -> oneshot::Receiver<anyhow::Result<Option<Vec<PathBuf>>>> {
        self.shared.pickers.files(Pick {
            prompt: options.prompt.map(String::from).unwrap_or_default(),
            files: options.files,
            folders: options.directories,
            multiple: options.multiple,
            new_name: None,
        })
    }

    fn prompt_for_new_path(
        &self,
        directory: &Path,
        suggested_name: Option<&str>,
    ) -> oneshot::Receiver<anyhow::Result<Option<PathBuf>>> {
        let name = suggested_name.unwrap_or_default();
        self.shared.pickers.place(directory, name)
    }

    fn can_select_mixed_files_and_dirs(&self) -> bool {
        true
    }

    fn reveal_path(&self, path: &Path) {
        self.open(path, true);
    }

    fn open_with_system(&self, path: &Path) {
        self.open(path, false);
    }

    fn on_quit(&self, callback: Box<dyn FnMut() -> bool>) {
        if ENDS_SILENTLY {
            *self.on_quit.borrow_mut() = Some(callback);
        } else {
            self.inner.on_quit(callback);
        }
    }

    fn on_reopen(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_reopen(callback);
    }

    fn on_system_sleep(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_system_sleep(callback);
    }

    fn on_system_wake(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_system_wake(callback);
    }

    /// There is no menu bar and no Dock, and on macOS asking for them makes a
    /// connection to the screen, which a login over SSH may not have.
    fn set_menus(&self, _menus: Vec<Menu>, _keymap: &Keymap) {}

    fn set_dock_menu(&self, _menu: Vec<MenuItem>, _keymap: &Keymap) {}

    fn on_app_menu_action(&self, callback: Box<dyn FnMut(&dyn Action)>) {
        self.inner.on_app_menu_action(callback);
    }

    fn on_will_open_app_menu(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_will_open_app_menu(callback);
    }

    fn on_validate_app_menu_command(&self, callback: Box<dyn FnMut(&dyn Action) -> bool>) {
        self.inner.on_validate_app_menu_command(callback);
    }

    fn thermal_state(&self) -> ThermalState {
        ThermalState::Nominal
    }

    fn on_thermal_state_change(&self, _callback: Box<dyn FnMut()>) {}

    fn prevent_idle_sleep(&self, reason: &str) -> Task<anyhow::Result<ActivityGuard>> {
        self.inner.prevent_idle_sleep(reason)
    }

    fn show_system_notification(&self, notification: SystemNotification) {
        self.shared.post(HostControl::Notify {
            tag: notification.tag.to_string(),
            title: notification.title.to_string(),
            body: notification.body.to_string(),
        });
    }

    fn dismiss_system_notification(&self, tag: &str) -> Task<()> {
        self.shared.post(HostControl::NotifyEnd {
            tag: tag.to_owned(),
        });
        Task::ready(())
    }

    fn on_system_notification_response(
        &self,
        callback: Box<dyn FnMut(SystemNotificationResponse)>,
    ) {
        *self.shared.on_notification.borrow_mut() = Some(callback);
    }

    fn compositor_name(&self) -> &'static str {
        "yebisu"
    }

    fn app_path(&self) -> anyhow::Result<PathBuf> {
        self.inner.app_path()
    }

    fn path_for_auxiliary_executable(&self, name: &str) -> anyhow::Result<PathBuf> {
        self.inner.path_for_auxiliary_executable(name)
    }

    fn set_cursor_style(&self, style: CursorStyle) {
        self.shared.set_cursor(format!("{style:?}"));
    }

    fn hide_cursor_until_mouse_moves(&self) {}

    fn is_cursor_visible(&self) -> bool {
        true
    }

    fn should_auto_hide_scrollbars(&self) -> bool {
        true
    }

    /// What was copied on the host or pasted by the client last. GPUI wants it
    /// at once, so there is no time to ask the client.
    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        self.shared.link.requests.clipboard()
    }

    fn write_to_clipboard(&self, item: ClipboardItem) {
        self.shared.link.requests.copy(item);
    }

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn read_from_primary(&self) -> Option<ClipboardItem> {
        self.shared.link.requests.primary()
    }

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn write_to_primary(&self, item: ClipboardItem) {
        self.shared.link.requests.select(item);
    }

    #[cfg(target_os = "macos")]
    fn read_from_find_pasteboard(&self) -> Option<ClipboardItem> {
        None
    }

    #[cfg(target_os = "macos")]
    fn write_to_find_pasteboard(&self, _item: ClipboardItem) {}

    fn write_credentials(
        &self,
        url: &str,
        username: &str,
        password: &[u8],
    ) -> Task<anyhow::Result<()>> {
        self.inner.write_credentials(url, username, password)
    }

    fn read_credentials(&self, url: &str) -> Task<anyhow::Result<Option<(String, Vec<u8>)>>> {
        self.inner.read_credentials(url)
    }

    fn delete_credentials(&self, url: &str) -> Task<anyhow::Result<()>> {
        self.inner.delete_credentials(url)
    }

    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        self.inner.keyboard_layout()
    }

    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        self.inner.keyboard_mapper()
    }

    fn on_keyboard_layout_change(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_keyboard_layout_change(callback);
    }
}
