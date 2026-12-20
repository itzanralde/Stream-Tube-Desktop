//! YouTube Android TV-inspired account picker shown before loading Home.
use crate::api::auth::{Account, account_lock_key, has_stored_account, other_accounts, stored_account};
use crate::store::{
    MAX_ACCOUNT_PASSWORD_LEN, has_account_password_for, password_lockout_remaining,
    record_password_failure, reset_password_lockout, verify_account_password_for,
};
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
    EasterEgg,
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

    fn lock_key(&self) -> String {
        self.account().map(account_lock_key).unwrap_or_else(|| "default".to_string())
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
    lockout_ticking: bool,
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
            lockout_ticking: false,
            focus,
        }
    }

    fn ensure_lockout_timer(&mut self, cx: &mut Context<Self>) {
        if self.lockout_ticking || password_lockout_remaining() <= 0 {
            return;
        }
        self.lockout_ticking = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
            let keep = this
                .update(cx, |this, cx| {
                    let rem = password_lockout_remaining();
                    if rem > 0 && this.unlock_target.is_some() {
                        cx.notify();
                        true
                    } else {
                        this.lockout_ticking = false;
                        cx.notify();
                        false
                    }
                })
                .unwrap_or(false);
            if !keep {
                break;
            }
        })
        .detach();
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
        let key = target.lock_key();
        if has_account_password_for(&key) {
            self.unlock_target = Some(target);
            self.pin_input.clear();
            self.pin_error = false;
            self.ensure_lockout_timer(cx);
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
        if password_lockout_remaining() > 0 {
            self.ensure_lockout_timer(cx);
            cx.notify();
            return;
        }
        let key = target.lock_key();
        if verify_account_password_for(&key, &self.pin_input) {
            reset_password_lockout();
            self.unlock_target = None;
            self.pin_input.clear();
            self.pin_error = false;
            match target {
                UnlockTarget::Active { .. } => cx.emit(PickerOutcome::EnterActive),
                UnlockTarget::Other { index, .. } => cx.emit(PickerOutcome::SwitchOther(index)),
            }
        } else {
            let (fails, remaining) = record_password_failure();
            self.pin_input.clear();
            if fails == 5 {
                self.unlock_target = None;
                self.pin_error = false;
                cx.emit(PickerOutcome::EasterEgg);
                return;
            }
            self.pin_error = true;
            if remaining > 0 {
                self.ensure_lockout_timer(cx);
            }
            cx.notify();
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        if self.unlock_target.is_some() {
            let locked = password_lockout_remaining() > 0;
            match key {
                "escape" => {
                    self.unlock_target = None;
                    self.pin_input.clear();
                    self.pin_error = false;
                    cx.notify();
                }
                "enter" if !locked => self.submit_pin(cx),
                "backspace" if !locked => {
                    self.pin_input.pop();
                    self.pin_error = false;
                    cx.notify();
                }
                _ if !locked => {
                    if !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.alt && !ev.keystroke.modifiers.platform {
                        if let Some(ch) = &ev.keystroke.key_char {
                            let cur = self.pin_input.chars().count();
                            if cur < MAX_ACCOUNT_PASSWORD_LEN && !ch.chars().any(|c| c.is_control()) {
                                let room = MAX_ACCOUNT_PASSWORD_LEN - cur;
                                let take: String = ch.chars().take(room).collect();
                                self.pin_input.push_str(&take);
                                self.pin_error = false;
                                cx.notify();
                            }
                        }
                    }
                }
                _ => {}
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
    let bg = if avatar_url.is_some() { rgb(0x18141A) } else { avatar_color(name) };
    let circle = div()
        .size(px(size_px))
        .rounded_full()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .bg(bg);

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

/// Renders 1 of 6 random abstract 3D-styled geometric compositions in the bottom-right corner,
/// matching the smooth layered pink/coral/magenta shapes from YouTube on Android TV.
fn render_corner_figure(kind: u8) -> Div {
    let base = div()
        .absolute()
        .bottom_0()
        .right_0()
        .w(px(520.))
        .h(px(300.))
        .overflow_hidden();

    match kind % 6 {
        // 0: Classic YouTube TV layered smooth waves / hills
        0 => base
            .child(
                div()
                    .absolute()
                    .bottom(px(-115.))
                    .right(px(-55.))
                    .w(px(340.))
                    .h(px(280.))
                    .rounded_full()
                    .bg(linear_gradient(
                        150.,
                        linear_color_stop(rgb(0xF86B9D), 0.),
                        linear_color_stop(rgb(0x9E194B), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(-135.))
                    .right(px(145.))
                    .w(px(310.))
                    .h(px(235.))
                    .rounded_full()
                    .bg(linear_gradient(
                        135.,
                        linear_color_stop(rgb(0xFF96BA), 0.),
                        linear_color_stop(rgb(0xC92D67), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(-125.))
                    .right(px(10.))
                    .w(px(270.))
                    .h(px(250.))
                    .rounded_full()
                    .bg(linear_gradient(
                        160.,
                        linear_color_stop(rgb(0xFFC4DA), 0.),
                        linear_color_stop(rgb(0xEA5388), 1.),
                    )),
            ),
        // 1: Overlapping glowing 3D spheres & soft ring
        1 => base
            .child(
                div()
                    .absolute()
                    .bottom(px(30.))
                    .right(px(95.))
                    .size(px(170.))
                    .rounded_full()
                    .border(px(18.))
                    .border_color(hsla(0.92, 0.85, 0.72, 0.22)),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(-60.))
                    .right(px(-35.))
                    .size(px(230.))
                    .rounded_full()
                    .bg(linear_gradient(
                        140.,
                        linear_color_stop(rgb(0xFF7AA8), 0.),
                        linear_color_stop(rgb(0x7A103B), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(-75.))
                    .right(px(135.))
                    .size(px(165.))
                    .rounded_full()
                    .bg(linear_gradient(
                        135.,
                        linear_color_stop(rgb(0xFFB3CD), 0.),
                        linear_color_stop(rgb(0xCF2E6A), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(110.))
                    .right(px(45.))
                    .size(px(74.))
                    .rounded_full()
                    .bg(linear_gradient(
                        130.,
                        linear_color_stop(rgb(0xFFD6E5), 0.),
                        linear_color_stop(rgb(0xE84B84), 1.),
                    )),
            ),
        // 2: Smooth layered concentric arches (sunset arcs)
        2 => base
            .child(
                div()
                    .absolute()
                    .bottom(px(-150.))
                    .right(px(-110.))
                    .size(px(420.))
                    .rounded_full()
                    .bg(linear_gradient(
                        145.,
                        linear_color_stop(rgb(0xDF3D78), 0.),
                        linear_color_stop(rgb(0x6D0B33), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(-135.))
                    .right(px(-85.))
                    .size(px(330.))
                    .rounded_full()
                    .bg(linear_gradient(
                        145.,
                        linear_color_stop(rgb(0xFF79A8), 0.),
                        linear_color_stop(rgb(0xAF1B54), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(-120.))
                    .right(px(-60.))
                    .size(px(240.))
                    .rounded_full()
                    .bg(linear_gradient(
                        145.,
                        linear_color_stop(rgb(0xFFC2D7), 0.),
                        linear_color_stop(rgb(0xE84680), 1.),
                    )),
            ),
        // 3: Soft rounded pills / ribbons rising from the corner
        3 => base
            .child(
                div()
                    .absolute()
                    .bottom(px(-40.))
                    .right(px(205.))
                    .w(px(110.))
                    .h(px(185.))
                    .rounded_full()
                    .bg(linear_gradient(
                        170.,
                        linear_color_stop(rgb(0xFF9EC0), 0.),
                        linear_color_stop(rgb(0xA1194D), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(-30.))
                    .right(px(95.))
                    .w(px(125.))
                    .h(px(235.))
                    .rounded_full()
                    .bg(linear_gradient(
                        170.,
                        linear_color_stop(rgb(0xFFC4D9), 0.),
                        linear_color_stop(rgb(0xD83873), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(-50.))
                    .right(px(-15.))
                    .w(px(130.))
                    .h(px(205.))
                    .rounded_full()
                    .bg(linear_gradient(
                        170.,
                        linear_color_stop(rgb(0xFF70A2), 0.),
                        linear_color_stop(rgb(0x7C0F3B), 1.),
                    )),
            ),
        // 4: Smooth rounded geometric blocks (Material-style)
        4 => base
            .child(
                div()
                    .absolute()
                    .bottom(px(-55.))
                    .right(px(125.))
                    .w(px(195.))
                    .h(px(195.))
                    .rounded(px(56.))
                    .bg(linear_gradient(
                        140.,
                        linear_color_stop(rgb(0xFF8FB6), 0.),
                        linear_color_stop(rgb(0x9E194C), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(-70.))
                    .right(px(-30.))
                    .w(px(220.))
                    .h(px(220.))
                    .rounded(px(64.))
                    .bg(linear_gradient(
                        145.,
                        linear_color_stop(rgb(0xFFC4DA), 0.),
                        linear_color_stop(rgb(0xDE3D79), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(115.))
                    .right(px(55.))
                    .w(px(86.))
                    .h(px(86.))
                    .rounded(px(28.))
                    .bg(linear_gradient(
                        135.,
                        linear_color_stop(rgb(0xFFE0EC), 0.),
                        linear_color_stop(rgb(0xF06295), 1.),
                    )),
            ),
        // 5: Floating glossy droplets / bubbles
        _ => base
            .child(
                div()
                    .absolute()
                    .bottom(px(-85.))
                    .right(px(-40.))
                    .size(px(240.))
                    .rounded_full()
                    .bg(linear_gradient(
                        140.,
                        linear_color_stop(rgb(0xFF82AE), 0.),
                        linear_color_stop(rgb(0x881340), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(10.))
                    .right(px(155.))
                    .size(px(118.))
                    .rounded_full()
                    .bg(linear_gradient(
                        135.,
                        linear_color_stop(rgb(0xFFBBD3), 0.),
                        linear_color_stop(rgb(0xD33570), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(135.))
                    .right(px(95.))
                    .size(px(62.))
                    .rounded_full()
                    .bg(linear_gradient(
                        135.,
                        linear_color_stop(rgb(0xFFD9E7), 0.),
                        linear_color_stop(rgb(0xEA5388), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(85.))
                    .right(px(22.))
                    .size(px(44.))
                    .rounded_full()
                    .bg(linear_gradient(
                        135.,
                        linear_color_stop(rgb(0xFFE6EF), 0.),
                        linear_color_stop(rgb(0xF472A0), 1.),
                    )),
            ),
    }
}

impl Render for AccountPicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = Self::entries();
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
            let entry_locked = has_account_password_for(&target.lock_key());

            let mut avatar_wrap = div()
                .relative()
                .p(px(4.))
                .rounded_full()
                .border_4()
                .border_color(if active_sel { white() } else { hsla(0., 0., 1., 0.16) })
                .child(render_avatar_circle(entry.account.as_ref(), 140.));

            if entry_locked {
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
            let lockout_secs = password_lockout_remaining();
            let locked = lockout_secs > 0;
            let lockout_msg = if locked {
                let mins = lockout_secs / 60;
                let secs = lockout_secs % 60;
                if crate::i18n::language() == crate::i18n::AppLanguage::Russian {
                    Some(format!("Повторите через {mins:02}:{secs:02}"))
                } else {
                    Some(format!("Try again in {mins:02}:{secs:02}"))
                }
            } else {
                None
            };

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
                            .when(lockout_msg.is_some(), |d| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(0xFF9F68))
                                        .child(lockout_msg.clone().unwrap_or_default()),
                                )
                            })
                            .when(!locked && self.pin_error, |d| {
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
                                            .bg(if locked { rgb(0x5B3544) } else { rgb(0xFF2E6E) })
                                            .when(!locked, |d| d.hover(|s| s.bg(rgb(0xFF4F87))).cursor_pointer())
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(if locked { hsla(0., 0., 1., 0.55) } else { white() })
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
