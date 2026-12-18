//! YouTube Android TV-inspired account picker shown before loading Home.
use crate::api::auth::{Account, has_stored_account, other_accounts, stored_account};
use crate::store::{has_account_password, verify_account_password};
use crate::ui::*;

pub fn tr(en: &'static str, ru: &'static str) -> &'static str {
    if crate::i18n::language() == crate::i18n::AppLanguage::Russian {
        ru
    } else {
        en
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerOutcome {
    EnterActive,
    SwitchOther(usize),
    Guest,
    AddAccount,
}

#[derive(Clone, Debug)]
enum UnlockTarget {
    Active { account: Option<Account> },
    Other { index: usize, account: Account },
}

impl UnlockTarget {
    fn account(&self) -> Option<&Account> {
        match self {
            Self::Active { account } => account.as_ref(),
            Self::Other { account, .. } => Some(account),
        }
    }
}

struct AccountEntry {
    account: Option<Account>,
    is_active: bool,
    switch_index: Option<usize>,
}

pub struct AccountPicker {
    figure: u8,
    selected: usize,
    unlock_target: Option<UnlockTarget>,
    pin_input: String,
    pin_error: bool,
    focus: FocusHandle,
}

impl EventEmitter<PickerOutcome> for AccountPicker {}

impl AccountPicker {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            figure: rand::random::<u8>() % 6,
            selected: 0,
            unlock_target: None,
            pin_input: String::new(),
            pin_error: false,
            focus,
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    fn entries() -> Vec<AccountEntry> {
        let mut list = Vec::new();
        if has_stored_account() {
            list.push(AccountEntry {
                account: stored_account(),
                is_active: true,
                switch_index: None,
            });
        }
        for (i, acc) in other_accounts().into_iter().enumerate() {
            list.push(AccountEntry {
                account: Some(acc),
                is_active: false,
                switch_index: Some(i),
            });
        }
        list
    }

    fn activate_account(&mut self, target: UnlockTarget, cx: &mut Context<Self>) {
        if has_account_password() {
            self.unlock_target = Some(target);
            self.pin_input.clear();
            self.pin_error = false;
            cx.notify();
            return;
        }
        match target {
            UnlockTarget::Active { .. } => cx.emit(PickerOutcome::EnterActive),
            UnlockTarget::Other { index, .. } => cx.emit(PickerOutcome::SwitchOther(index)),
        }
    }

    fn submit_pin(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.unlock_target.clone() else {
            return;
        };
        if verify_account_password(&self.pin_input) {
            self.unlock_target = None;
            self.pin_input.clear();
            self.pin_error = false;
            match target {
                UnlockTarget::Active { .. } => cx.emit(PickerOutcome::EnterActive),
                UnlockTarget::Other { index, .. } => cx.emit(PickerOutcome::SwitchOther(index)),
            }
        } else {
            self.pin_error = true;
            self.pin_input.clear();
            cx.notify();
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        if self.unlock_target.is_some() {
            match key {
                "escape" => {
                    self.unlock_target = None;
                    self.pin_input.clear();
                    self.pin_error = false;
                    cx.notify();
                }
                "enter" => self.submit_pin(cx),
                "backspace" => {
                    self.pin_input.pop();
                    self.pin_error = false;
                    cx.notify();
                }
                _ => {
                    if !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.alt && !ev.keystroke.modifiers.platform {
                        if let Some(ch) = &ev.keystroke.key_char {
                            if !ch.chars().any(|c| c.is_control()) && self.pin_input.chars().count() < 64 {
                                self.pin_input.push_str(ch);
                                self.pin_error = false;
                                cx.notify();
                            }
                        }
                    }
                }
            }
            cx.stop_propagation();
            return;
        }

        let entries = Self::entries();
        // Items: [accounts..., AddAccount, WatchAsGuest]
        let total = entries.len() + 2;
        match key {
            "left" => {
                self.selected = if self.selected == 0 { total - 1 } else { self.selected - 1 };
                cx.notify();
                cx.stop_propagation();
            }
            "right" => {
                self.selected = (self.selected + 1) % total;
                cx.notify();
                cx.stop_propagation();
            }
            "down" => {
                self.selected = total - 1;
                cx.notify();
                cx.stop_propagation();
            }
            "up" => {
                if self.selected == total - 1 {
                    self.selected = 0;
                    cx.notify();
                }
                cx.stop_propagation();
            }
            "enter" | "space" => {
                if self.selected < entries.len() {
                    let e = &entries[self.selected];
                    let target = match e.switch_index {
                        Some(idx) => UnlockTarget::Other {
                            index: idx,
                            account: e.account.clone().unwrap_or_default(),
                        },
                        None => UnlockTarget::Active { account: e.account.clone() },
                    };
                    self.activate_account(target, cx);
                } else if self.selected == entries.len() {
                    cx.emit(PickerOutcome::AddAccount);
                } else {
                    cx.emit(PickerOutcome::Guest);
                }
                cx.stop_propagation();
            }
            _ => {}
        }
    }
}

fn avatar_color(name: &str) -> Rgba {
    const PALETTE: [u32; 6] = [
        0xFF2E00, // YouTube TV bright red-orange (like "L" in photo)
        0xE91E63, // Magenta
        0x1E88E5, // Blue
        0x8E24AA, // Purple
        0x00897B, // Teal
        0xF4511E, // Deep orange
    ];
    let mut hash = 0usize;
    for b in name.bytes() {
        hash = hash.wrapping_mul(31).wrapping_add(b as usize);
    }
    rgb(PALETTE[hash % PALETTE.len()])
}

fn render_avatar_circle(account: Option<&Account>, size_px: f32) -> Div {
    let name = account.map(|a| a.name.as_str()).filter(|s| !s.is_empty()).unwrap_or("Stream Tube");
    let initial = name.chars().next().unwrap_or('S').to_uppercase().to_string();
    let avatar_url = account.and_then(|a| a.avatar.as_ref()).filter(|u| !u.is_empty()).cloned();
    let circle = div()
        .size(px(size_px))
        .rounded_full()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .bg(avatar_color(name));

    if let Some(url) = avatar_url {
        circle.child(img(SharedString::from(url)).size_full().rounded_full().object_fit(ObjectFit::Cover))
    } else {
        circle.child(
            div()
                .text_size(px(size_px * 0.42))
                .font_weight(FontWeight::BOLD)
                .text_color(white())
                .child(initial),
        )
    }
}

/// Renders the decorative layered pink shapes + 1 of 6 random cute corner figures
/// peeking up from the bottom-right corner, inspired by YouTube on Android TV.
fn render_corner_figure(kind: u8) -> Div {
    let character = match kind % 6 {
        // 0: Cute cloud/ghost buddy (inspired by the YouTube TV kids character)
        0 => div()
            .relative()
            .w(px(116.))
            .h(px(108.))
            // little waving arms
            .child(div().absolute().top(px(46.)).left(px(0.)).w(px(22.)).h(px(14.)).rounded_full().bg(rgb(0xFFF3F7)))
            .child(div().absolute().top(px(40.)).right(px(0.)).w(px(22.)).h(px(14.)).rounded_full().bg(rgb(0xFFF3F7)))
            // round fluffy body
            .child(
                div()
                    .absolute()
                    .top(px(14.))
                    .left(px(13.))
                    .w(px(90.))
                    .h(px(88.))
                    .rounded_full()
                    .bg(rgb(0xFFF3F7))
                    .border_2()
                    .border_color(rgb(0xF4B6CB))
                    // eyes
                    .child(div().absolute().top(px(30.)).left(px(22.)).size(px(9.)).rounded_full().bg(rgb(0x3D1528)))
                    .child(div().absolute().top(px(30.)).right(px(22.)).size(px(9.)).rounded_full().bg(rgb(0x3D1528)))
                    // rosy cheeks
                    .child(div().absolute().top(px(42.)).left(px(13.)).w(px(14.)).h(px(8.)).rounded_full().bg(rgb(0xFF9EB8)))
                    .child(div().absolute().top(px(42.)).right(px(13.)).w(px(14.)).h(px(8.)).rounded_full().bg(rgb(0xFF9EB8)))
                    // smile
                    .child(div().absolute().top(px(44.)).left(px(37.)).w(px(16.)).h(px(9.)).rounded_b_full().bg(rgb(0xE85D88))),
            ),
        // 1: Cozy pink-eared kitty
        1 => div()
            .relative()
            .w(px(116.))
            .h(px(112.))
            // ears
            .child(div().absolute().top(px(6.)).left(px(18.)).w(px(28.)).h(px(32.)).rounded_t_full().bg(rgb(0xFFE9F0)).border_2().border_color(rgb(0xF29BB8)))
            .child(div().absolute().top(px(6.)).right(px(18.)).w(px(28.)).h(px(32.)).rounded_t_full().bg(rgb(0xFFE9F0)).border_2().border_color(rgb(0xF29BB8)))
            // head
            .child(
                div()
                    .absolute()
                    .top(px(22.))
                    .left(px(13.))
                    .w(px(90.))
                    .h(px(82.))
                    .rounded_full()
                    .bg(rgb(0xFFE9F0))
                    .border_2()
                    .border_color(rgb(0xF29BB8))
                    // happy eyes
                    .child(div().absolute().top(px(28.)).left(px(20.)).w(px(12.)).h(px(6.)).rounded_t_full().border_t_2().border_color(rgb(0x3D1528)))
                    .child(div().absolute().top(px(28.)).right(px(20.)).w(px(12.)).h(px(6.)).rounded_t_full().border_t_2().border_color(rgb(0x3D1528)))
                    // pink nose & cheeks
                    .child(div().absolute().top(px(38.)).left(px(40.)).w(px(10.)).h(px(7.)).rounded_full().bg(rgb(0xFF6B9A)))
                    .child(div().absolute().top(px(38.)).left(px(12.)).w(px(13.)).h(px(8.)).rounded_full().bg(rgb(0xFFA6C1)))
                    .child(div().absolute().top(px(38.)).right(px(12.)).w(px(13.)).h(px(8.)).rounded_full().bg(rgb(0xFFA6C1)))
                    // whiskers
                    .child(div().absolute().top(px(38.)).left(px(-6.)).w(px(16.)).h(px(2.)).bg(rgb(0xD87A9B)))
                    .child(div().absolute().top(px(45.)).left(px(-6.)).w(px(16.)).h(px(2.)).bg(rgb(0xD87A9B)))
                    .child(div().absolute().top(px(38.)).right(px(-6.)).w(px(16.)).h(px(2.)).bg(rgb(0xD87A9B)))
                    .child(div().absolute().top(px(45.)).right(px(-6.)).w(px(16.)).h(px(2.)).bg(rgb(0xD87A9B))),
            ),
        // 2: Cozy bear
        2 => div()
            .relative()
            .w(px(116.))
            .h(px(112.))
            .child(div().absolute().top(px(10.)).left(px(14.)).size(px(28.)).rounded_full().bg(rgb(0xF7D3B5)).child(div().absolute().inset(px(6.)).rounded_full().bg(rgb(0xE89C84))))
            .child(div().absolute().top(px(10.)).right(px(14.)).size(px(28.)).rounded_full().bg(rgb(0xF7D3B5)).child(div().absolute().inset(px(6.)).rounded_full().bg(rgb(0xE89C84))))
            .child(
                div()
                    .absolute()
                    .top(px(22.))
                    .left(px(13.))
                    .w(px(90.))
                    .h(px(84.))
                    .rounded_full()
                    .bg(rgb(0xF7D3B5))
                    .child(div().absolute().top(px(26.)).left(px(22.)).size(px(9.)).rounded_full().bg(rgb(0x2D1B14)))
                    .child(div().absolute().top(px(26.)).right(px(22.)).size(px(9.)).rounded_full().bg(rgb(0x2D1B14)))
                    // snout
                    .child(
                        div()
                            .absolute()
                            .top(px(36.))
                            .left(px(27.))
                            .w(px(36.))
                            .h(px(26.))
                            .rounded_full()
                            .bg(rgb(0xFFF3E6))
                            .child(div().absolute().top(px(5.)).left(px(13.)).w(px(10.)).h(px(7.)).rounded_full().bg(rgb(0x3D231A)))
                            .child(div().absolute().top(px(14.)).left(px(12.)).w(px(12.)).h(px(6.)).rounded_b_full().bg(rgb(0xE8728C))),
                    ),
            ),
        // 3: Playful bunny
        3 => div()
            .relative()
            .w(px(116.))
            .h(px(122.))
            // tall ears
            .child(div().absolute().top(px(0.)).left(px(24.)).w(px(22.)).h(px(46.)).rounded_full().bg(rgb(0xFFFFFF)).child(div().absolute().top(px(8.)).left(px(5.)).w(px(12.)).h(px(28.)).rounded_full().bg(rgb(0xFF9EBB))))
            .child(div().absolute().top(px(0.)).right(px(24.)).w(px(22.)).h(px(46.)).rounded_full().bg(rgb(0xFFFFFF)).child(div().absolute().top(px(8.)).left(px(5.)).w(px(12.)).h(px(28.)).rounded_full().bg(rgb(0xFF9EBB))))
            .child(
                div()
                    .absolute()
                    .top(px(34.))
                    .left(px(15.))
                    .w(px(86.))
                    .h(px(80.))
                    .rounded_full()
                    .bg(rgb(0xFFFFFF))
                    .child(div().absolute().top(px(26.)).left(px(20.)).size(px(9.)).rounded_full().bg(rgb(0x331624)))
                    .child(div().absolute().top(px(26.)).right(px(20.)).size(px(9.)).rounded_full().bg(rgb(0x331624)))
                    .child(div().absolute().top(px(36.)).left(px(11.)).w(px(13.)).h(px(7.)).rounded_full().bg(rgb(0xFFA8C4)))
                    .child(div().absolute().top(px(36.)).right(px(11.)).w(px(13.)).h(px(7.)).rounded_full().bg(rgb(0xFFA8C4)))
                    .child(div().absolute().top(px(36.)).left(px(38.)).w(px(10.)).h(px(6.)).rounded_full().bg(rgb(0xFF6E9A))),
            ),
        // 4: Cute mini retro TV-bot
        4 => div()
            .relative()
            .w(px(116.))
            .h(px(114.))
            // antenna
            .child(div().absolute().top(px(2.)).left(px(52.)).size(px(12.)).rounded_full().bg(rgb(0xFF709A)))
            .child(div().absolute().top(px(12.)).left(px(56.)).w(px(4.)).h(px(16.)).bg(rgb(0xF6C3D5)))
            // rounded bot head
            .child(
                div()
                    .absolute()
                    .top(px(24.))
                    .left(px(11.))
                    .w(px(94.))
                    .h(px(80.))
                    .rounded_2xl()
                    .bg(rgb(0xFFF0F5))
                    .border_2()
                    .border_color(rgb(0xF29CB9))
                    // visor screen
                    .child(
                        div()
                            .absolute()
                            .top(px(16.))
                            .left(px(12.))
                            .w(px(70.))
                            .h(px(44.))
                            .rounded_xl()
                            .bg(rgb(0x281020))
                            .child(div().absolute().top(px(14.)).left(px(14.)).size(px(11.)).rounded_full().bg(rgb(0x64F5E8)))
                            .child(div().absolute().top(px(14.)).right(px(14.)).size(px(11.)).rounded_full().bg(rgb(0x64F5E8)))
                            .child(div().absolute().top(px(29.)).left(px(28.)).w(px(14.)).h(px(6.)).rounded_b_full().bg(rgb(0xFF7FA8))),
                    ),
            ),
        // 5: Pink axolotl buddy
        _ => div()
            .relative()
            .w(px(124.))
            .h(px(108.))
            // side frills
            .child(div().absolute().top(px(26.)).left(px(2.)).w(px(18.)).h(px(10.)).rounded_full().bg(rgb(0xFF5E96)))
            .child(div().absolute().top(px(40.)).left(px(0.)).w(px(18.)).h(px(10.)).rounded_full().bg(rgb(0xFF5E96)))
            .child(div().absolute().top(px(26.)).right(px(2.)).w(px(18.)).h(px(10.)).rounded_full().bg(rgb(0xFF5E96)))
            .child(div().absolute().top(px(40.)).right(px(0.)).w(px(18.)).h(px(10.)).rounded_full().bg(rgb(0xFF5E96)))
            // face
            .child(
                div()
                    .absolute()
                    .top(px(16.))
                    .left(px(16.))
                    .w(px(92.))
                    .h(px(84.))
                    .rounded_full()
                    .bg(rgb(0xFFC2D7))
                    .border_2()
                    .border_color(rgb(0xFF8FB6))
                    .child(div().absolute().top(px(28.)).left(px(20.)).size(px(9.)).rounded_full().bg(rgb(0x361124)))
                    .child(div().absolute().top(px(28.)).right(px(20.)).size(px(9.)).rounded_full().bg(rgb(0x361124)))
                    .child(div().absolute().top(px(42.)).left(px(33.)).w(px(26.)).h(px(10.)).rounded_b_full().bg(rgb(0xE84B7D))),
            ),
    };

    div()
        .absolute()
        .bottom_0()
        .right_0()
        .w(px(420.))
        .h(px(240.))
        .overflow_hidden()
        // back pink hill
        .child(div().absolute().bottom(px(-75.)).right(px(-30.)).w(px(250.)).h(px(210.)).rounded_full().bg(rgb(0xC93D6F)))
        // left foreground pink curve (like the YouTube TV abstract 3D blobs)
        .child(div().absolute().bottom(px(-95.)).right(px(130.)).w(px(230.)).h(px(180.)).rounded_full().bg(rgb(0xE96592)))
        // front bright pink hill
        .child(div().absolute().bottom(px(-85.)).right(px(20.)).w(px(210.)).h(px(195.)).rounded_full().bg(rgb(0xF698B8)))
        // random cute character peeking from behind the hill
        .child(div().absolute().bottom(px(58.)).right(px(64.)).child(character))
}

impl Render for AccountPicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = Self::entries();
        let has_pw = has_account_password();
        let add_idx = entries.len();
        let guest_idx = entries.len() + 1;

        let mut cards = div().flex().flex_wrap().items_start().justify_center().gap_10();

        for (i, entry) in entries.iter().enumerate() {
            let active_sel = self.selected == i;
            let name = entry
                .account
                .as_ref()
                .map(|a| a.name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "YouTube".to_string());
            let handle = entry
                .account
                .as_ref()
                .and_then(|a| a.handle.clone())
                .filter(|s| !s.is_empty());
            let target = match entry.switch_index {
                Some(idx) => UnlockTarget::Other {
                    index: idx,
                    account: entry.account.clone().unwrap_or_default(),
                },
                None => UnlockTarget::Active { account: entry.account.clone() },
            };

            let mut avatar_wrap = div()
                .relative()
                .p(px(4.))
                .rounded_full()
                .border_4()
                .border_color(if active_sel { white() } else { hsla(0., 0., 1., 0.16) })
                .child(render_avatar_circle(entry.account.as_ref(), 140.));

            if has_pw {
                avatar_wrap = avatar_wrap.child(
                    div()
                        .absolute()
                        .bottom(px(4.))
                        .right(px(4.))
                        .size(px(30.))
                        .rounded_full()
                        .bg(rgb(0x23101D))
                        .border_2()
                        .border_color(white())
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("lock").size_3p5().text_color(white())),
                );
            }

            cards = cards.child(
                div()
                    .id(("picker-acct", i))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .cursor_pointer()
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered && this.selected != i {
                            this.selected = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.activate_account(target.clone(), cx);
                    }))
                    .child(avatar_wrap)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_0p5()
                            .max_w(px(176.))
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(white())
                                    .truncate()
                                    .child(name),
                            )
                            .when_some(handle, |d, h| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .text_color(hsla(0., 0., 1., 0.72))
                                        .truncate()
                                        .child(h),
                                )
                            }),
                    ),
            );
        }

        // Add account circular button
        let add_sel = self.selected == add_idx;
        cards = cards.child(
            div()
                .id("picker-add-account")
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .cursor_pointer()
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered && this.selected != add_idx {
                        this.selected = add_idx;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(PickerOutcome::AddAccount)))
                .child(
                    div()
                        .p(px(4.))
                        .rounded_full()
                        .border_4()
                        .border_color(if add_sel { white() } else { hsla(0., 0., 1., 0.) })
                        .child(
                            div()
                                .size(px(140.))
                                .rounded_full()
                                .bg(if add_sel { hsla(0., 0., 1., 0.28) } else { hsla(0., 0., 1., 0.18) })
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon("plus").size_12().text_color(white())),
                        ),
                )
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(white())
                        .child(tr("Add account", "Добавить аккаунт")),
                ),
        );

        let guest_sel = self.selected == guest_idx;
        let guest_btn = div()
            .id("picker-guest")
            .px_6()
            .py_2p5()
            .rounded_full()
            .bg(if guest_sel { hsla(0., 0., 1., 0.30) } else { hsla(0., 0., 1., 0.16) })
            .border_2()
            .border_color(if guest_sel { white() } else { hsla(0., 0., 1., 0.12) })
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(white())
            .cursor_pointer()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered && this.selected != guest_idx {
                    this.selected = guest_idx;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(PickerOutcome::Guest)))
            .child(tr("Watch as guest", "Смотреть как гость"));

        let mut root = div()
            .id("account-picker")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(rgb(0x09030A))
            // YouTube TV crimson-magenta gradient backdrop
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(linear_gradient(
                        130.,
                        linear_color_stop(rgb(0x0A030B), 0.),
                        linear_color_stop(rgb(0x8E1444), 1.),
                    )),
            )
            .child(render_corner_figure(self.figure))
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_between()
                    .py_12()
                    .px_8()
                    // Top center Stream Tube logo (like YouTube logo in the TV screen)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .child(logo(px(34.)))
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(5.))
                                    .text_2xl()
                                    .font_weight(FontWeight::BOLD)
                                    .child(div().text_color(white()).child("Stream"))
                                    .child(div().text_color(rgb(0xFF4F87)).child("Tube")),
                            ),
                    )
                    // Center account circles
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_8()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(hsla(0., 0., 1., 0.85))
                                    .child(tr("Who's watching?", "Кто смотрит?")),
                            )
                            .child(cards),
                    )
                    // Bottom Watch as guest button
                    .child(guest_btn),
            );

        if let Some(target) = &self.unlock_target {
            let acc = target.account();
            let acc_name = acc
                .map(|a| a.name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Stream Tube".to_string());
            let dots = "•".repeat(self.pin_input.chars().count());
            let empty_pin = self.pin_input.is_empty();

            root = root.child(
                div()
                    .id("picker-lock-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(hsla(0., 0., 0., 0.65))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.unlock_target = None;
                        this.pin_input.clear();
                        this.pin_error = false;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .id("picker-lock-card")
                            .w(px(360.))
                            .p_6()
                            .rounded_2xl()
                            .bg(rgb(0x1D0E19))
                            .border_1()
                            .border_color(hsla(0., 0., 1., 0.2))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_4()
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(render_avatar_circle(acc, 72.))
                            .child(div().text_base().font_weight(FontWeight::BOLD).text_color(white()).child(acc_name))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(hsla(0., 0., 1., 0.78))
                                    .child(tr("Enter local password to unlock", "Введите пароль для входа в аккаунт")),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .px_4()
                                    .py_2p5()
                                    .rounded_xl()
                                    .bg(hsla(0., 0., 0., 0.45))
                                    .border_1()
                                    .border_color(if self.pin_error { rgb(0xFF5252).into() } else { hsla(0., 0., 1., 0.28) })
                                    .flex()
                                    .items_center()
                                    .min_h(px(40.))
                                    .child(
                                        div()
                                            .text_base()
                                            .text_color(if empty_pin { hsla(0., 0., 1., 0.4) } else { white() })
                                            .child(if empty_pin {
                                                tr("Password", "Пароль").to_string()
                                            } else {
                                                dots
                                            }),
                                    )
                                    .child(div().w(px(2.)).h(px(18.)).ml_0p5().bg(rgb(0xFF4F87))),
                            )
                            .when(self.pin_error, |d| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(0xFF7B7B))
                                        .child(tr("Incorrect password", "Неверный пароль")),
                                )
                            })
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("pin-cancel")
                                            .px_4()
                                            .py_2()
                                            .rounded_full()
                                            .bg(hsla(0., 0., 1., 0.14))
                                            .hover(|s| s.bg(hsla(0., 0., 1., 0.24)))
                                            .text_sm()
                                            .text_color(white())
                                            .cursor_pointer()
                                            .child(tr("Cancel", "Отмена"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.unlock_target = None;
                                                this.pin_input.clear();
                                                this.pin_error = false;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("pin-unlock")
                                            .px_5()
                                            .py_2()
                                            .rounded_full()
                                            .bg(rgb(0xFF2E6E))
                                            .hover(|s| s.bg(rgb(0xFF4F87)))
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(white())
                                            .cursor_pointer()
                                            .child(tr("Unlock", "Войти"))
                                            .on_click(cx.listener(|this, _, _, cx| this.submit_pin(cx))),
                                    ),
                            ),
                    ),
            );
        }

        root
    }
}
