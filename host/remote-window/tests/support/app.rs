//! A small app with one of everything a window has to get right. It says what
//! it knows as text, which the client reads.

use std::{ops::Range, rc::Rc};

use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, InteractiveElement, IntoElement, KeyBinding,
    KeyBindingContextPredicate, MouseButton, ParentElement, PathBuilder, PathPromptOptions, Pixels,
    Platform, Point, Render, StatefulInteractiveElement, Styled, SystemNotification,
    UTF16Selection, Window, WindowBounds, WindowKind, WindowOptions, actions, canvas, div, fill,
    linear_color_stop, linear_gradient, point, px, rgb, size,
};

actions!(app, [Submit]);

pub struct Main {
    field: Entity<Field>,
    taps: usize,
    menu: bool,
    dragged: Option<f32>,
    picked: String,
    clicked: String,
    keys: String,
    focus: FocusHandle,
    other: Option<gpui::AnyWindowHandle>,
    spins: bool,
    turns: usize,
    /// How often it was painted with nobody in front of it, and what it knew.
    away: String,
    aways: usize,
}

impl Main {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        window.set_window_title("Test app");
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        cx.observe_window_activation(window, |_, _, cx| cx.notify())
            .detach();
        cx.observe_window_appearance(window, |_, _, cx| cx.notify())
            .detach();
        let this = cx.weak_entity();
        cx.on_system_notification_response(move |response, cx| {
            let tag = response.tag.to_string();
            let _ = this.update(cx, |this, cx| {
                this.clicked = tag;
                cx.notify();
            });
        });
        Self {
            field: cx.new(Field::new),
            taps: 0,
            menu: false,
            dragged: None,
            picked: "nothing".to_owned(),
            clicked: "none".to_owned(),
            keys: String::new(),
            focus,
            other: None,
            spins: false,
            turns: 0,
            away: String::new(),
            aways: 0,
        }
    }

    fn open_other(&mut self, kind: WindowKind, cx: &mut Context<Self>) {
        let bounds = Bounds {
            origin: point(px(50.0), px(40.0)),
            size: size(px(320.0), px(180.0)),
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            kind,
            ..WindowOptions::default()
        };
        let other = cx.open_window(options, |_, cx| cx.new(|_| Other { taps: 0, turns: 0 }));
        self.other = other.ok().map(Into::into);
    }

    /// As a mod does it: it looks when it is painted, and tells the person if
    /// nobody is in front of the window.
    fn look(&mut self, window: &Window, cx: &Context<Self>) {
        if window.is_window_active() {
            return;
        }
        self.aways += 1;
        self.away = format!("away {} visible {}", self.aways, window.is_visible());
        cx.show_system_notification(SystemNotification {
            tag: "away".into(),
            title: "Nobody looks".into(),
            body: "".into(),
            actions: Vec::new(),
        });
    }

    fn pick(&mut self, multiple: bool, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple,
            prompt: Some("Take".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = match answer.await {
                Ok(Ok(Some(paths))) => format!("{paths:?}"),
                Ok(Ok(None)) => "cancelled".to_owned(),
                other => format!("{other:?}"),
            };
            let _ = this.update(cx, |this, cx| {
                this.picked = picked;
                cx.notify();
            });
        })
        .detach();
    }
}

fn button(id: &'static str) -> gpui::Stateful<gpui::Div> {
    div().id(id).w(px(180.0)).h(px(24.0)).child(id)
}

impl Render for Main {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.spins {
            self.turns += 1;
            self.look(window, cx);
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        let size = window.viewport_size();
        let state = [
            format!("taps {}", self.taps),
            format!(
                "size {}x{}@{}",
                size.width,
                size.height,
                window.scale_factor()
            ),
            format!("active {}", window.is_window_active()),
            format!("hovered {}", window.is_window_hovered()),
            format!("{:?}", window.appearance()),
            format!("menu {}", self.menu),
            format!("dragged {:?}", self.dragged),
            format!("picked {}", self.picked),
            format!("clicked {}", self.clicked),
            format!("keys {}", self.keys),
            self.away.clone(),
        ];
        let left = div()
            .flex()
            .flex_col()
            .w(px(400.0))
            .children(state.into_iter().map(|line| div().h(px(20.0)).child(line)))
            .child(button("tap me").on_click(cx.listener(|this, _, _, cx| {
                this.taps += 1;
                cx.notify();
            })))
            .child(
                div()
                    .id("row")
                    .group("row")
                    .flex()
                    .h(px(24.0))
                    .child(div().w(px(150.0)).child("a row"))
                    .child(
                        div()
                            .id("on hover")
                            .w(px(200.0))
                            .invisible()
                            .group_hover("row", |style| style.visible())
                            .child("only on hover")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.taps += 100;
                                cx.notify();
                            })),
                    ),
            )
            .child(button("has a menu").on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.menu = true;
                    cx.notify();
                }),
            ))
            .child(button("has a tooltip").tooltip(|_, cx| cx.new(|_| Tip).into()))
            .child(
                button("a handle")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.dragged = Some(0.0);
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                        if this.dragged.is_some() && event.dragging() {
                            this.dragged = Some(event.position.x.into());
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.dragged = None;
                            cx.notify();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.dragged = None;
                            cx.notify();
                        }),
                    ),
            )
            .child(button("copy").on_click(|_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string("copied here".to_owned()));
            }))
            .child(button("a link").on_click(|_, _, cx| cx.open_url("https://example.com/")))
            .child(button("a file").on_click(|_, _, cx| cx.reveal_path("/etc/hosts".as_ref())))
            .child(button("tell").on_click(|_, _, cx| {
                cx.show_system_notification(SystemNotification {
                    tag: "tag".into(),
                    title: "Built".into(),
                    body: "in 3 s".into(),
                    actions: Vec::new(),
                });
            }))
            .child(button("untell").on_click(|_, _, cx| {
                cx.dismiss_system_notification("tag").detach();
            }))
            .child(
                button("pick one")
                    .on_click(cx.listener(|this, _, window, cx| this.pick(false, window, cx))),
            )
            .child(
                button("pick many")
                    .on_click(cx.listener(|this, _, window, cx| this.pick(true, window, cx))),
            )
            .child(
                button("popup")
                    .on_click(cx.listener(|this, _, _, cx| this.open_other(WindowKind::PopUp, cx))),
            )
            .child(
                button("window").on_click(
                    cx.listener(|this, _, _, cx| this.open_other(WindowKind::Normal, cx)),
                ),
            )
            .child(button("spin").on_click(cx.listener(|this, _, _, cx| {
                this.spins = !this.spins;
                cx.notify();
            })));
        let rows = (0..50).map(|row| div().h(px(30.0)).child(format!("line {row}")));
        let right = div()
            .flex()
            .flex_col()
            .w(px(400.0))
            .child(self.field.clone())
            .child(
                div()
                    .id("rows")
                    .h(px(200.0))
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(picture().w(px(300.0)).h(px(200.0)))
            .child(div().child(format!("turn {}", self.turns % 2)));
        div()
            .size_full()
            .flex()
            .bg(rgb(0x0020_2020))
            .text_color(rgb(0x00ff_ffff))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                let key = &event.keystroke;
                if key.modifiers.shift {
                    this.keys.push_str("shift-");
                }
                if key.modifiers.platform {
                    this.keys.push_str("cmd-");
                }
                this.keys.push_str(&key.key);
                if key.modifiers.platform && key.key_char.is_some() {
                    this.keys.push_str(" with text");
                }
                this.keys.push(' ');
                cx.notify();
            }))
            .child(left)
            .child(right)
    }
}

/// A gradient under a curve.
fn picture() -> impl IntoElement + Styled {
    canvas(
        |_, _, _| {},
        |bounds: Bounds<Pixels>, (), window, _| {
            let red = linear_color_stop(rgb(0x00ff_0000), 0.0);
            let blue = linear_color_stop(rgb(0x0000_00ff), 1.0);
            window.paint_quad(fill(bounds, linear_gradient(90.0, red, blue)));
            let mut path = PathBuilder::stroke(px(3.0));
            path.move_to(bounds.origin);
            path.curve_to(bounds.bottom_right(), bounds.top_right());
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(0x00ff_ff00));
            }
        },
    )
}

struct Tip;

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child("the tooltip")
    }
}

struct Other {
    taps: usize,
    /// Moves from the first tap on.
    turns: usize,
}

impl Render for Other {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        if self.taps > 0 {
            self.turns += 1;
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x0040_4040))
            .text_color(rgb(0x00ff_ffff))
            .child(format!("other {}x{}", size.width, size.height))
            .child(format!("other taps {}", self.taps))
            .child(format!("other turn {}", self.turns))
            .child(
                button("tap the other").on_click(cx.listener(|this, _, _, cx| {
                    this.taps += 1;
                    cx.notify();
                })),
            )
            .child(button("close").on_click(|_, window, _| window.remove_window()))
    }
}

/// A text field that knows how to compose.
struct Field {
    text: String,
    focus: FocusHandle,
}

impl Field {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            text: String::new(),
            focus: cx.focus_handle(),
        }
    }
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (entity, focus) = (cx.entity(), self.focus.clone());
        div()
            .id("field")
            .w(px(300.0))
            .h(px(30.0))
            .track_focus(&self.focus)
            .key_context("Field")
            .on_action(cx.listener(|this, _: &Submit, _, cx| {
                this.text = "submitted".to_owned();
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.focus.focus(window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_key_down(|event, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                }
            })
            .child(format!("text <{}>", self.text))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, cx| {
                        let handler = ElementInputHandler::new(bounds, entity.clone());
                        window.handle_input(&focus, handler, cx);
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        Some(self.text.clone())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.text.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.text.push_str(text);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }

    /// Ten points per character, so the caret is easy to check.
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let x = bounds.origin.x + px(range.start as f32 * 10.0);
        Some(Bounds {
            origin: point(x, bounds.origin.y),
            size: size(px(0.0), px(30.0)),
        })
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

/// Runs until the process is killed or the last window is gone.
pub fn run(platform: Rc<dyn Platform>) {
    gpui::Application::with_platform(platform).run(|cx: &mut App| {
        let os = cx.platform_info().os;
        let field = KeyBindingContextPredicate::Identifier("Field".into());
        let submit = KeyBinding::load_with_dummy_mapper(
            "secondary-enter",
            Box::new(Submit),
            Some(Rc::new(field)),
            false,
            None,
            os,
        );
        cx.bind_keys(submit);
        let options = WindowOptions::default();
        let opened = cx.open_window(options, |window, cx| cx.new(|cx| Main::new(window, cx)));
        if let Err(error) = opened {
            eprintln!("no window: {error}");
            cx.quit();
        }
    });
}
