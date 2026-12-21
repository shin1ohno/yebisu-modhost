import { View, div } from "gpui-kit";
import { v_flex } from "gpui-base";
import { exec, run } from "herdr";

// Two gateway calls at init: one command the renderer's Policy allows and one
// it does not. A key on the focused element opens a URL with that key event's
// permission; the outcome of each open is shown.
export default class Attach extends View {
  init(_props, cx) {
    this.focus = cx.focus_handle();
    this.focus.focus();
    this.sent = ["allowed.command", "not.allowed"].map((command) => {
      try {
        run(command);
        return `${command}=sent`;
      } catch (error) {
        return `${command}=${String(error)}`;
      }
    });
    this.opens = [];
  }

  render(_cx) {
    return v_flex()
      .size_full()
      .child(
        div()
          .id("surface")
          .size_full()
          .tab_index(1)
          .track_focus(this.focus)
          .on_key_down((event, cx) => {
            if (event.key !== "o") return;
            // Called here, while the key event is current: the only time its
            // permission can be retained.
            const opening = exec("open", ["https://example.com/"]);
            cx.spawn(async (cx) => {
              try {
                await opening;
                this.opens.push("ok");
              } catch (error) {
                this.opens.push(String(error));
              }
              cx.notify();
            });
          }),
      )
      .child(div().child(`gateway=${this.sent.join(",")}`))
      .child(div().child(`opens=[${this.opens.join("][")}]`));
  }
}
