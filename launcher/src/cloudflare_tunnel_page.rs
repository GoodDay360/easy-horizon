//! The Cloudflare Tunnel page: save public tunnel hostnames and link one to a local Minecraft
//! address (`127.0.0.1:<port>`). The bridge runs in a hidden helper process of the launcher, so
//! it keeps listening after the launcher window closes and the running game stays connected.

use super::*;
use horizon_launcher::easy::tunnel;

pub(crate) struct CloudflareTunnelUi {
    pub(crate) host: line_edit::LineEdit,
    pub(crate) host_focus: FocusHandle,
    pub(crate) host_focused: bool,
    pub(crate) port: line_edit::LineEdit,
    pub(crate) port_focus: FocusHandle,
    pub(crate) port_focused: bool,
    config: tunnel::Config,
    status: Option<tunnel::RuntimeStatus>,
    running: bool,
    error: Option<String>,
    copied: Option<String>,
    refreshed: Option<Instant>,
    ensured_token: Option<String>,
    ensured_at: Option<Instant>,
}

impl CloudflareTunnelUi {
    pub(crate) fn new(cx: &mut Context<Launcher>) -> Self {
        let state = tunnel::load_state();
        Self {
            host: line_edit::LineEdit::new(String::new(), 200, 32),
            host_focus: cx.focus_handle(),
            host_focused: false,
            port: line_edit::LineEdit::new(String::new(), 5, 6),
            port_focus: cx.focus_handle(),
            port_focused: false,
            config: state.config,
            status: state.status,
            running: state.running,
            error: None,
            copied: None,
            refreshed: None,
            ensured_token: None,
            ensured_at: None,
        }
    }
}

impl Launcher {
    pub(crate) fn cloudflare_tick(&mut self) {
        let due = self
            .cloudflare
            .refreshed
            .is_none_or(|at| at.elapsed() >= Duration::from_millis(500));
        if !due {
            return;
        }
        self.cloudflare.refreshed = Some(Instant::now());
        let state = tunnel::refresh_state();
        let was_running = self.cloudflare.running;
        self.cloudflare.config = state.config;
        self.cloudflare.status = state.status;
        self.cloudflare.running = state.running;
        if !was_running && self.cloudflare.running {
            self.cloudflare.error = None;
        }
        if let Some(active) = self.cloudflare.config.active.clone() {
            let new_token = self.cloudflare.ensured_token.as_deref() != Some(active.token.as_str());
            let retry = !self.cloudflare.running
                && self
                    .cloudflare
                    .ensured_at
                    .is_none_or(|at| at.elapsed() >= Duration::from_secs(3));
            if new_token || retry {
                self.cloudflare.ensured_token = Some(active.token);
                self.cloudflare.ensured_at = Some(Instant::now());
                if let Err(error) = tunnel::ensure_daemon() {
                    self.cloudflare.error = Some(error);
                }
            }
        } else {
            self.cloudflare.ensured_token = None;
            self.cloudflare.ensured_at = None;
        }
    }

    fn cloudflare_apply(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.cloudflare.error = None;
                self.cloudflare.copied = None;
                self.cloudflare.ensured_token = None;
                self.cloudflare.ensured_at = None;
                self.cloudflare.refreshed = None;
                self.cloudflare_tick();
            }
            Err(error) => self.cloudflare.error = Some(error),
        }
    }

    fn cloudflare_link_input(&mut self) {
        let host = self.cloudflare.host.text().trim().to_owned();
        let port = match tunnel::parse_port(self.cloudflare.port.text()) {
            Ok(port) => port,
            Err(error) => {
                self.cloudflare.error = Some(error);
                return;
            }
        };
        let result = tunnel::link(&host, port).map(|_| ());
        if result.is_ok() {
            self.cloudflare.host.set(String::new());
            self.cloudflare.port.set(String::new());
        }
        self.cloudflare_apply(result);
    }

    fn cloudflare_field(&mut self, port: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.theme;
        let focused = if port {
            self.cloudflare.port_focused
        } else {
            self.cloudflare.host_focused
        };
        let placeholder: &'static str = if port {
            "auto"
        } else {
            "mc.example.com"
        };
        let width = if port { 72. } else { 300. };
        let id = if port {
            "cloudflare-tunnel-port"
        } else {
            "cloudflare-tunnel-host"
        };
        let focus = if port {
            self.cloudflare.port_focus.clone()
        } else {
            self.cloudflare.host_focus.clone()
        };
        let input = if port {
            div().child(if glass_ui::flat() {
                line_edit::content_in_width(&self.cloudflare.port, &t, focused, placeholder)
            } else {
                line_edit::content_with(
                    &self.cloudflare.port,
                    &t,
                    focused,
                    false,
                    false,
                    placeholder.into(),
                )
            })
        } else {
            div().child(if glass_ui::flat() {
                line_edit::content_in_width(&self.cloudflare.host, &t, focused, placeholder)
            } else {
                line_edit::content_with(
                    &self.cloudflare.host,
                    &t,
                    focused,
                    false,
                    false,
                    placeholder.into(),
                )
            })
        };
        let field = div()
            .id(id)
            .track_focus(&focus)
            .flex()
            .items_center()
            .w(px(width))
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
            .child(input)
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                let focus = if port {
                    &this.cloudflare.port_focus
                } else {
                    &this.cloudflare.host_focus
                };
                window.focus(focus, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                let key = if port {
                    line_edit::handle(&mut this.cloudflare.port, ev, cx)
                } else {
                    line_edit::handle(&mut this.cloudflare.host, ev, cx)
                };
                match key {
                    line_edit::Key::Pass => return,
                    line_edit::Key::Escape => window.blur(cx),
                    line_edit::Key::Enter => this.cloudflare_link_input(),
                    line_edit::Key::Edited => this.cloudflare.error = None,
                    _ => {}
                }
                cx.stop_propagation();
                cx.notify();
            }));
        if port {
            line_edit::mouse(field, cx, |this| &mut this.cloudflare.port)
        } else {
            line_edit::mouse(field, cx, |this| &mut this.cloudflare.host)
        }
    }

    /// The Cloudflare Tunnel page.
    pub(crate) fn cloudflare_tunnel_page(&mut self, cx: &mut Context<Self>) -> Div {
        self.cloudflare_tick();
        let t = self.theme;
        let active = self.cloudflare.config.active.clone();
        let matching = active.as_ref().and_then(|active| {
            self.cloudflare
                .status
                .as_ref()
                .filter(|status| tunnel::status_matches(status, active))
                .cloned()
        });
        let copied = self.cloudflare.copied.clone();

        // Active tunnel card.
        let mut active_card = plate(&t)
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(20.))
            .child(
                text(theme::HEADING)
                    .text_color(t.ink)
                    .child(tr("Linked tunnel")),
            );
        if let Some(active) = active.clone() {
            let matches = matching.clone();
            let ready = matches
                .as_ref()
                .is_some_and(|status| status.error.is_none() && !status.local_addr.is_empty())
                && self.cloudflare.running;
            active_card = active_card
                .child(
                    div()
                        .font_family(theme::MONO)
                        .text_size(px(15.))
                        .text_color(t.ink)
                        .child(active.host.clone()),
                )
                .child(if ready {
                    let address = matches
                        .as_ref()
                        .map(|s| s.local_addr.clone())
                        .unwrap_or_default();
                    let is_copied = copied.as_deref() == Some(address.as_str());
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .px(px(10.))
                                .py(px(6.))
                                .bg(t.well)
                                .font_family(theme::MONO)
                                .text_size(px(13.))
                                .text_color(t.ink)
                                .child(address.clone()),
                        )
                        .child(
                            button(
                                "cloudflare-copy-address",
                                if is_copied { "Copied" } else { "Copy address" },
                                Kind::Secondary,
                                &t,
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                copy_to_clipboard(
                                    cx,
                                    gpui::ClipboardItem::new_string(address.clone()),
                                );
                                this.cloudflare.copied = Some(address.clone());
                                cx.notify();
                            })),
                        )
                        .child(
                            text(theme::CAPTION)
                                .text_color(t.muted)
                                .child(tr(
                                    "Add this address as a server in Minecraft Multiplayer.",
                                )),
                        )
                        .into_any_element()
                } else if let Some(error) = matches.as_ref().and_then(|s| s.error.clone()) {
                    text(theme::CAPTION)
                        .text_color(t.danger)
                        .child(tr(&error).to_string())
                        .into_any_element()
                } else {
                    text(theme::CAPTION)
                        .text_color(t.warn)
                        .child(tr("Starting the tunnel helper…"))
                        .into_any_element()
                })
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            button("cloudflare-unlink", "Unlink", Kind::Ghost, &t).on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| {
                                    let result = tunnel::unlink();
                                    this.cloudflare_apply(result);
                                    cx.notify();
                                }),
                            ),
                        ),
                );
        } else {
            active_card = active_card.child(
                text(theme::CAPTION)
                    .text_color(t.muted)
                    .child(tr(
                        "No tunnel is linked. Enter a public hostname below to link one.",
                    )),
            );
        }

        // Add / link form.
        let host_field = self.cloudflare_field(false, cx);
        let port_field = self.cloudflare_field(true, cx);
        let form = plate(&t)
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(20.))
            .child(
                text(theme::HEADING)
                    .text_color(t.ink)
                    .child(tr("Add a tunnel hostname")),
            )
            .child(
                text(theme::CAPTION)
                    .text_color(t.muted)
                    .child(tr(
                        "Use the public hostname of the Cloudflare Tunnel (for example mc.example.com). The local port is optional; leave it blank to choose a free one, which is saved for later. No cloudflared installation is needed.",
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(host_field)
                    .child(port_field)
                    .child(
                        button("cloudflare-link", "Link", Kind::Primary, &t).on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.cloudflare_link_input();
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .children(self.cloudflare.error.clone().map(|error| {
                text(theme::CAPTION)
                    .text_color(t.danger)
                    .child(tr(&error).to_string())
            }));

        // Saved hostnames.
        let mut saved = plate(&t)
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(20.))
            .child(
                text(theme::HEADING)
                    .text_color(t.ink)
                    .child(tr("Saved hostnames")),
            );
        let hosts = self.cloudflare.config.hosts.clone();
        if hosts.is_empty() {
            saved = saved.child(
                text(theme::CAPTION)
                    .text_color(t.muted)
                    .child(tr("No tunnel hostnames saved yet.")),
            );
        } else {
            for saved_host in hosts {
                let is_active = self
                    .cloudflare
                    .config
                    .active
                    .as_ref()
                    .is_some_and(|a| a.host == saved_host.host);
                let address = if is_active {
                    if self.cloudflare.running {
                        matching
                            .as_ref()
                            .map(|status| status.local_addr.clone())
                            .filter(|addr| !addr.is_empty())
                    } else {
                        None
                    }
                } else if saved_host.port != 0 {
                    Some(format!("127.0.0.1:{}", saved_host.port))
                } else {
                    None
                };
                let detail_text = match &address {
                    Some(addr) => trf("Local address: {address}", &[("address", addr.as_str())]),
                    None => tr("Local port chosen when linked").to_string(),
                };
                let detail = text(theme::CAPTION).child(detail_text).into_any_element();
                let mut actions = div().flex().gap(px(6.));
                if let Some(addr) = address.clone() {
                    let is_copied = copied.as_deref() == Some(addr.as_str());
                    actions = actions.child(
                        button(
                            format!("cloudflare-copy-{}", saved_host.host),
                            if is_copied { "Copied" } else { "Copy" },
                            Kind::Ghost,
                            &t,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            copy_to_clipboard(
                                cx,
                                gpui::ClipboardItem::new_string(addr.clone()),
                            );
                            this.cloudflare.copied = Some(addr.clone());
                            cx.notify();
                        })),
                    );
                }
                if !is_active {
                    let host = saved_host.host.clone();
                    let port = saved_host.port;
                    actions = actions.child(
                        button(
                            format!("cloudflare-use-{}", saved_host.host),
                            "Link",
                            Kind::Secondary,
                            &t,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let result = tunnel::link(&host, port).map(|_| ());
                            this.cloudflare_apply(result);
                            cx.notify();
                        })),
                    );
                } else {
                    actions = actions.child(
                        button(
                            format!("cloudflare-stop-{}", saved_host.host),
                            "Unlink",
                            Kind::Ghost,
                            &t,
                        )
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            let result = tunnel::unlink();
                            this.cloudflare_apply(result);
                            cx.notify();
                        })),
                    );
                }
                let host_for_delete = saved_host.host.clone();
                actions = actions.child(
                    button(
                        format!("cloudflare-delete-{}", saved_host.host),
                        "Delete",
                        Kind::Ghost,
                        &t,
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let result = tunnel::remove_host(&host_for_delete);
                        if this
                            .cloudflare
                            .config
                            .active
                            .as_ref()
                            .is_some_and(|a| a.host == host_for_delete)
                        {
                            this.cloudflare.ensured_token = None;
                            this.cloudflare.ensured_at = None;
                        }
                        this.cloudflare_apply(result);
                        cx.notify();
                    })),
                );
                saved = saved.child(slot_row(
                    None,
                    div()
                        .font_family(theme::MONO)
                        .text_size(px(14.))
                        .child(saved_host.host),
                    Some(detail),
                    Some(actions.into_any_element()),
                    &t,
                ));
            }
        }

        let note = text(theme::CAPTION).text_color(t.muted).child(tr(
            "The tunnel bridge runs in the background and stays available after Easy Horizon closes, so the game can keep using it. Unlink stops it.",
        ));

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(page_header(
                "Cloudflare Tunnel",
                "Join a Minecraft server shared through a Cloudflare Tunnel without installing cloudflared.",
                &t,
            ))
            .child(active_card)
            .child(form)
            .child(saved)
            .child(note)
    }
}

