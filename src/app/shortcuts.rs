//! Match each key against its own modifiers. A frame may include key-up,
//! a change of modifiers and another shortcut, interleaved with typed text.
use super::*;
use crate::panes::SplitAxis;
use egui::Modifiers;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shortcut {
    Quit,
    Open,
    ReopenClosed,
    New,
    Save,
    SaveAs,
    Close,
    Settings,
    Print,
    Search,
    Next,
    Previous,
    SplitRight,
    SplitDown,
    ClosePane,
}

impl Shortcut {
    fn from_key(key: Key, mods: Modifiers, mac: bool, split: bool) -> Option<Self> {
        // egui's consume_key ignores extra Shift/Alt modifiers. Preserve
        // editor commands such as ⇧⌘P and ⌘F12 exactly as delivered.
        let command = Modifiers::COMMAND;
        let shifted = command | Modifiers::SHIFT;
        let alt = command | Modifiers::ALT;
        Some(match key {
            Key::Q if mods.matches_exact(command) => Self::Quit,
            Key::F4 if !mac && mods.matches_exact(Modifiers::ALT) => Self::Quit,
            Key::O if mods.matches_exact(command) => Self::Open,
            Key::O if mods.matches_exact(shifted) => Self::Search,
            // Shift+Command+T belongs to hanging indents and AutoSum.
            Key::R if mods.matches_exact(shifted) => Self::ReopenClosed,
            Key::N if mods.matches_exact(command) => Self::New,
            Key::S if mods.matches_exact(command) => Self::Save,
            Key::S if mods.matches_exact(shifted) => Self::SaveAs,
            Key::F12 if mods.matches_exact(Modifiers::NONE) => Self::SaveAs,
            Key::F12 if mods.matches_exact(Modifiers::SHIFT) => Self::Save,
            Key::W | Key::F4 if mods.matches_exact(command) => Self::Close,
            Key::Comma if mods.matches_exact(command) => Self::Settings,
            Key::P if mods.matches_exact(command) => Self::Print,
            Key::Tab if mods.matches_exact(Modifiers::CTRL) => Self::Next,
            Key::Tab if mods.matches_exact(Modifiers::CTRL | Modifiers::SHIFT) => Self::Previous,
            Key::ArrowRight if mods.matches_exact(alt) => Self::SplitRight,
            Key::ArrowDown if mods.matches_exact(alt) => Self::SplitDown,
            Key::W if split && mods.matches_exact(alt) => Self::ClosePane,
            _ => return None,
        })
    }
}

impl WeaveApp {
    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        let blocked = self.host_dialog_open()
            || self.editor_blocks_host_navigation()
            || ctx.memory(|m| m.top_modal_layer().is_some());
        let mac = ctx.os().is_mac();
        let split = self.panes.is_split();
        let mut pressed = Vec::new();
        ctx.input_mut(|input| {
            input.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat,
                    ..
                } = event
                else {
                    return true;
                };
                let Some(action) = Shortcut::from_key(*key, *modifiers, mac, split) else {
                    return true;
                };
                if blocked
                    && matches!(
                        action,
                        Shortcut::SplitRight | Shortcut::SplitDown | Shortcut::ClosePane
                    )
                {
                    return true;
                }
                // Holding a key must not close a succession of tabs, create
                // many documents or repeatedly split the focused pane.
                if !repeat
                    || matches!(
                        action,
                        Shortcut::Next
                            | Shortcut::Previous
                            | Shortcut::Save
                            | Shortcut::SaveAs
                            | Shortcut::Search
                    )
                {
                    pressed.push(action);
                }
                // Consume file commands under modals, too. Otherwise an editor
                // could return them through the hosted command channel.
                false
            });
        });
        if pressed.contains(&Shortcut::Quit) {
            self.request_quit(ctx);
            return;
        }
        if blocked {
            return;
        }
        self.pdf_history_shortcuts(ctx);
        for action in pressed {
            let current = self.host.workspace.active();
            match action {
                Shortcut::Quit => unreachable!("quit is handled before other keys"),
                Shortcut::Open => self.actions.push_back(Action::OpenDialog),
                Shortcut::ReopenClosed => self.actions.push_back(Action::ReopenClosed),
                Shortcut::New => {
                    let kind = current
                        .and_then(|id| self.host.workspace.tab(id))
                        .map(|t| t.kind)
                        .unwrap_or(DocumentKind::Text);
                    self.actions.push_back(Action::New(kind));
                }
                Shortcut::Save | Shortcut::SaveAs => {
                    if let Some(id) = current {
                        self.actions
                            .push_back(Action::Save(id, action == Shortcut::SaveAs));
                    }
                }
                Shortcut::Close => {
                    if let Some(id) = current {
                        self.window_close(ctx, WindowClose::Tab(id));
                    }
                }
                Shortcut::Settings => self.preferences = true,
                Shortcut::Next | Shortcut::Previous => self.next_tab(action == Shortcut::Previous),
                Shortcut::Print => self.begin_print(ctx),
                Shortcut::Search => self.start_tab_search(ctx),
                Shortcut::SplitRight => {
                    self.actions
                        .push_back(Action::Split(SplitAxis::LeftRight, None, None))
                }
                Shortcut::SplitDown => {
                    self.actions
                        .push_back(Action::Split(SplitAxis::TopBottom, None, None))
                }
                Shortcut::ClosePane => self
                    .actions
                    .push_back(Action::ClosePane(self.panes.focused_id())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_app;
    use super::*;

    fn key(key: Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers: Modifiers::COMMAND,
            pressed: true,
            repeat: false,
        }
    }

    #[test]
    fn mixed_shortcuts_stay_in_key_order_and_repeated_close_is_consumed() {
        let mut host = Host::default();
        let id = host.new_document(DocumentKind::PlainText).unwrap();
        let mut app = test_app(host);
        let ctx = egui::Context::default();
        let editor_event = key(Key::B);
        // egui derives repeats from keys still down on the next frame.
        app.preferences = true;
        ctx.begin_pass(egui::RawInput {
            events: vec![key(Key::W), key(Key::N), key(Key::F4)],
            ..Default::default()
        });
        app.shortcuts(&ctx);
        assert!(ctx.input(|i| i.events.is_empty()));
        ctx.end_pass().textures_delta.clear();
        app.preferences = false;
        ctx.begin_pass(egui::RawInput {
            events: vec![
                key(Key::S),
                editor_event.clone(),
                key(Key::W),
                key(Key::N),
                key(Key::F4),
                key(Key::O),
            ],
            ..Default::default()
        });
        app.shortcuts(&ctx);
        assert!(app.close_plan.is_none() && app.close_after_input.is_none());
        assert!(matches!(app.actions.pop_front(), Some(Action::Save(tab, false)) if tab == id));
        assert!(matches!(app.actions.pop_front(), Some(Action::OpenDialog)));
        assert!(app.actions.is_empty());
        assert_eq!(ctx.input(|i| i.events.clone()), [editor_event]);
        ctx.end_pass().textures_delta.clear();
    }
}
