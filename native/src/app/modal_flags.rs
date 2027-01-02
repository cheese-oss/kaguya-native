//! Events reporting the runtime flags that a modal screen saves and restores.

use super::*;

impl InteractiveApp {
    /// The flags a modal screen can save, under their event field names.
    pub(super) fn modal_context(&self) -> [(&'static str, i32); 5] {
        [
            ("modal_flag_a", self.runtime.modal_flag_a),
            ("modal_flag_b", self.runtime.modal_flag_b),
            ("overlay_visible", self.runtime.overlay_visible),
            ("skip_flags", self.runtime.skip_flags),
            ("auto_flags", self.runtime.auto_flags),
        ]
    }

    /// `before` is `modal_context()` from before the screen changed it. A
    /// screen that leaves `modal_flag_a` alone does not report it.
    pub(super) fn emit_modal_enter(
        &mut self,
        event: &str,
        before: [(&'static str, i32); 5],
        with_modal_flag_a: bool,
    ) {
        let reported = |name: &str| with_modal_flag_a || name != "modal_flag_a";
        let mut data = Map::new();
        data.insert("action".into(), json!("enter"));
        for (name, value) in before {
            if reported(name) {
                data.insert(format!("saved_{name}"), json!(value));
            }
        }
        for (name, value) in self.modal_context() {
            if reported(name) && name.starts_with("context_") {
                data.insert(name.into(), json!(value));
            }
        }
        self.runtime.vm.emit(event, data);
    }

    pub(super) fn emit_modal_leave(
        &mut self,
        event: &str,
        action: &str,
        restored: bool,
        with_modal_flag_a: bool,
    ) {
        let mut data = Map::new();
        data.insert("action".into(), json!(action));
        data.insert("restored".into(), json!(restored));
        for (name, value) in self.modal_context() {
            if with_modal_flag_a || name != "modal_flag_a" {
                data.insert(name.into(), json!(value));
            }
        }
        self.runtime.vm.emit(event, data);
    }
}
