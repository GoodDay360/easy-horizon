//! easy-horizon: Settings' offline names. Each is a name the game plays as with no Microsoft
//! account and no session (single-player and offline-mode servers): Play as and Remove for each,
//! then a field to add one (`account::valid_offline_name`).

use super::*;

impl Launcher {
    /// The offline names' rows, then the row that adds one.
    pub(crate) fn offline_rows(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut rows = div().flex().flex_col();
        let plays = self.accounts.offline_selected().map(str::to_owned);
        for (i, name) in self.accounts.offline.clone().into_iter().enumerate() {
            let playing = plays.as_ref() == Some(&name);
            let mut actions = div().flex().gap(px(4.));
            if !playing {
                let who = name.clone();
                actions = actions.child(
                    button(format!("offline-play-{i}"), "Play as", Kind::Secondary, &t).on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.offline_change(|a| a.play_offline(&who));
                            cx.notify();
                        }),
                    ),
                );
            }
            let who = name.clone();
            actions = actions.child(
                button(format!("offline-remove-{i}"), "Remove", Kind::Ghost, &t).on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.offline_change(|a| {
                            a.remove_offline(&who);
                            Ok(())
                        });
                        cx.notify();
                    }),
                ),
            );
            rows = rows.child(account_row(
                Some(self.profile_heads.draw(None, 32., 8., self.scale, &t)),
                name,
                Some(
                    div()
                        .child(tr(if playing {
                            "Offline name · plays"
                        } else {
                            "Offline name"
                        }))
                        .into_any_element(),
                ),
                actions,
                &t,
            ));
        }
        rows.child(self.offline_add_row(cx))
    }

    /// The field and the Add button.
    fn offline_add_row(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let focused = self.offline_focused;
        let placeholder = tr("Name, 3 to 16 letters, digits or _");
        let field = div()
            .id("offline-name")
            .track_focus(&self.offline_focus)
            .flex()
            .items_center()
            .w(px(220.))
            .h(px(30.))
            .px(px(12.))
            .overflow_hidden()
            .bg(if focused {
                t.accent.opacity(0.12)
            } else {
                t.well
            })
            .font_family(theme::MONO)
            .text_size(px(12.))
            .cursor_text()
            .child(if glass_ui::flat() {
                line_edit::content_in_width(&self.offline_input, &t, focused, placeholder)
            } else {
                line_edit::content_with(
                    &self.offline_input,
                    &t,
                    focused,
                    false,
                    false,
                    placeholder.into(),
                )
            })
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                window.focus(&this.offline_focus, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                match line_edit::handle(&mut this.offline_input, ev, cx) {
                    line_edit::Key::Pass => return,
                    line_edit::Key::Escape => window.blur(cx),
                    line_edit::Key::Enter => this.offline_add(),
                    line_edit::Key::Edited => this.offline_error = None,
                    _ => {}
                }
                cx.stop_propagation();
                cx.notify();
            }));
        let field = line_edit::mouse(field, cx, |this| &mut this.offline_input);
        let add = button("offline-add", "Add", Kind::Secondary, &t).on_click(cx.listener(
            |this, _: &ClickEvent, _, cx| {
                this.offline_add();
                cx.notify();
            },
        ));
        let controls = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(field)
            .child(add);
        let detail = match &self.offline_error {
            Some(why) => div().text_color(t.danger).child(why.clone()),
            None => div().child(tr(
                "Play with no Microsoft account: single-player and servers in offline mode. \
                 Online-mode servers refuse it.",
            )),
        };
        index_row(
            0,
            tr("Add an offline name"),
            Some(detail.into_any_element()),
            Some(controls.into_any_element()),
            &t,
        )
    }

    /// Adds the field's name and plays as it.
    fn offline_add(&mut self) {
        let name = self.offline_input.text().trim().to_owned();
        let mut added = false;
        self.offline_change(|a| {
            a.add_offline(&name)?;
            added = true;
            Ok(())
        });
        if added {
            self.offline_input.set(String::new());
        }
    }

    /// One change to `accounts.json`, read fresh and saved; a refusal is shown under the field.
    fn offline_change(&mut self, change: impl FnOnce(&mut Accounts) -> Result<(), String>) {
        let mut accounts = Accounts::load();
        match change(&mut accounts).and_then(|()| accounts.save()) {
            Ok(()) => {
                self.accounts = accounts;
                self.offline_error = None;
                // An offline name passes the owner gate (no keychain read here: the next Play
                // asks again after one is removed).
                if self.accounts.offline_selected().is_some() {
                    self.owner = Some(true);
                }
            }
            Err(e) => self.offline_error = Some(e),
        }
    }
}
