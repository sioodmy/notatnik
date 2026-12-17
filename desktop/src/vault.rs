use super::*;
use zeroize::{Zeroize, Zeroizing};

#[derive(Default)]
pub(crate) struct Entry {
    pub pin_mode: bool,
    pin: Zeroizing<String>,
    initial_pin: Zeroizing<String>,
    error: Option<(&'static str, Instant)>,
}

pub(crate) struct PrivacyColors {
    pub ink: Rgba,
    pub surface: Rgba,
    pub line: Rgba,
    pub badge: Rgba,
}

pub(crate) fn colors(c: Colors) -> PrivacyColors {
    if c.dark() {
        PrivacyColors {
            ink: rgb(0xd1baff),
            surface: rgb(0x251f36),
            line: rgb(0x4d4066),
            badge: rgb(0x3a2f50),
        }
    } else {
        PrivacyColors {
            ink: rgb(0x64449a),
            surface: rgb(0xf5f0ff),
            line: rgb(0xded1f3),
            badge: rgb(0xeae0fa),
        }
    }
}

pub(crate) fn lock_mark(size: f32, color: Rgba, open: f32) -> impl IntoElement {
    let mark = canvas(
        |_, _, _| {},
        move |bounds, _, w, _| {
            let scale = size / 27.;
            let at = |x, y| {
                point(
                    bounds.origin.x + px(x * scale),
                    bounds.origin.y + px(y * scale),
                )
            };
            let top = 7.5 - open * 1.8;
            let right = 18. + open * 2.8;
            let mut path = PathBuilder::stroke(px(1.8 * scale));
            path.move_to(at(6., 14.));
            path.line_to(at(6., top));
            path.cubic_bezier_to(at(right, top), at(6., top - 6.), at(right, top - 6.));
            path.line_to(at(right, 14. - open * 4.5));
            path.move_to(at(12., 18.5));
            path.line_to(at(12., 21.));
            if let Ok(path) = path.build() {
                w.paint_path(path, color);
            }
        },
    )
    .size(px(size))
    .flex_none();
    let scale = size / 27.;
    div()
        .size(px(size))
        .flex_none()
        .relative()
        .child(mark)
        .child(
            div()
                .absolute()
                .left(px(3. * scale))
                .top(px(14. * scale))
                .w(px(18. * scale))
                .h(px(11. * scale))
                .rounded(px(3.5 * scale))
                .border(px(1.8 * scale))
                .border_color(color),
        )
}

#[derive(Default)]
pub(crate) struct LockMotion {
    book: Option<String>,
    target: f32,
    origin: f32,
    started: Option<Instant>,
}

impl LockMotion {
    pub fn update(&mut self, book: Option<&Book>, reduced: bool, w: &mut Window) {
        let id = book.map(|book| book.id.as_str());
        let target = if book.is_some_and(|book| book.unlocked) {
            1.
        } else {
            0.
        };
        if reduced || id != self.book.as_deref() {
            self.book = id.map(str::to_owned);
            self.target = target;
            self.started = None;
        } else if target != self.target {
            self.origin = self.progress();
            self.target = target;
            self.started = Some(Instant::now());
        }
        if let Some(started) = self.started {
            if started.elapsed() < Duration::from_millis(300) {
                w.request_animation_frame();
            } else {
                self.started = None;
            }
        }
    }

    pub fn progress(&self) -> f32 {
        self.started.map_or(self.target, |started| {
            let t = (started.elapsed().as_secs_f32() / 0.3).min(1.);
            let eased = 1. - (1. - t).powi(3);
            self.origin + (self.target - self.origin) * eased
        })
    }
}

impl Notebook {
    pub(crate) fn privacy_badge(&self) -> Div {
        let p = colors(self.colors());
        row()
            .flex_none()
            .gap(px(5.))
            .px_2()
            .py(px(2.))
            .rounded(px(8.))
            .bg(p.badge)
            .text_color(p.ink)
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(lock_mark(13., p.ink, 0.))
            .child(self.t("Prywatna", "Private"))
    }

    pub(crate) fn open_vault_entry(&mut self, w: &mut Window, cx: &mut Cx) {
        self.vault_method(self.active().and_then(|b| b.pin_length).is_some(), w, cx);
    }

    fn vault_method(&mut self, pin_mode: bool, w: &mut Window, cx: &mut Cx) {
        self.vault_entry = Entry {
            pin_mode,
            ..Entry::default()
        };
        self.secret = input("", self.t("Hasło lub PIN", "Password or PIN"), true, w, cx);
        self.form = input("", self.t("Powtórz hasło", "Repeat password"), true, w, cx);
        if pin_mode {
            self.focus.focus(w, cx);
        } else {
            self.secret.update(cx, |s, cx| s.focus(w, cx));
        }
    }

    fn pin_length(&self) -> Option<usize> {
        self.active()
            .and_then(|b| if b.protected { b.pin_length } else { Some(6) })
    }

    pub(crate) fn vault_digit(&mut self, digit: Option<char>, w: &mut Window, cx: &mut Cx) {
        if self.busy.is_some() {
            return;
        }
        self.vault_entry.error = None;
        if let Some(digit) = digit {
            let limit = self.pin_length().unwrap_or(1024);
            if self.vault_entry.pin.len() < limit {
                self.vault_entry.pin.push(digit);
            }
            if limit <= 12 && self.vault_entry.pin.len() == limit {
                self.submit_vault(w, cx);
            }
        } else {
            self.vault_entry.pin.pop();
        }
    }

    pub(crate) fn vault_error(&mut self, message: &'static str) {
        self.vault_entry.error = Some((message, Instant::now()));
        self.vault_entry.pin.zeroize();
    }

    pub(crate) fn submit_vault(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(book) = self.active() else { return };
        let first = !book.protected;
        let password = if self.vault_entry.pin_mode {
            let length = self.vault_entry.pin.len();
            if !self
                .pin_length()
                .map_or(length >= 6, |expected| expected == length)
            {
                return;
            }
            if first {
                if self.vault_entry.initial_pin.is_empty() {
                    self.vault_entry.initial_pin = std::mem::take(&mut self.vault_entry.pin);
                    return;
                }
                if *self.vault_entry.initial_pin != *self.vault_entry.pin {
                    self.vault_error(self.t(
                        "Kody PIN się różnią. Powtórz PIN.",
                        "The PINs differ. Enter the PIN again.",
                    ));
                    return;
                }
            }
            Zeroizing::new(self.vault_entry.pin.to_string())
        } else {
            let password = Zeroizing::new(self.secret.read(cx).value().to_string());
            if password.is_empty() {
                return;
            }
            if first && password.trim().chars().count() < 8 {
                self.vault_error(self.t(
                    "Hasło musi mieć co najmniej 8 znaków.",
                    "Use at least 8 characters.",
                ));
                return;
            }
            if first
                && self.form.read(cx).value().is_empty()
                && self.secret.read(cx).focus_handle(cx).is_focused(w)
            {
                self.form.update(cx, |input, cx| input.focus(w, cx));
                return;
            }
            if first && password.as_str() != self.form.read(cx).value().as_str() {
                self.vault_error(self.t(
                    "Hasła się różnią. Sprawdź oba pola.",
                    "The passwords differ. Check both fields.",
                ));
                return;
            }
            password
        };
        let book_id = book.id.clone();
        self.vault_entry.error = None;
        self.vault_entry.pin.zeroize();
        self.vault_entry.initial_pin.zeroize();
        self.secret.update(cx, |s, cx| s.set_value("", w, cx));
        self.form.update(cx, |s, cx| s.set_value("", w, cx));
        self.command(
            Effect::Unlock,
            json!({"op":"unlock", "bookId":book_id, "password":password.as_str()}),
            cx,
        );
    }

    pub(crate) fn vault_dialog(&self, w: &mut Window, cx: &Cx) -> Div {
        let c = self.colors();
        let p = colors(c);
        let pin_mode = self.vault_entry.pin_mode;
        let length = self.pin_length();
        let auto = length.is_some_and(|len| len <= 12);
        let first = self.active().is_some_and(|b| !b.protected);
        let checking = self.busy == Some(Effect::Unlock);
        let entered = if checking && pin_mode {
            length.unwrap_or(6)
        } else {
            self.vault_entry.pin.len()
        };
        let mut feedback = div().min_h(px(21.)).text_center();
        let mut contents = col().w_full().gap_3();
        let mut fields = col().w_full().gap_2();
        if pin_mode {
            let prompt = if !first {
                self.t("Wpisz PIN", "Enter PIN")
            } else if self.vault_entry.initial_pin.is_empty() {
                self.t("Ustaw 6-cyfrowy PIN", "Set a 6-digit PIN")
            } else {
                self.t("Powtórz PIN", "Confirm PIN")
            };
            let mut dots = row().h(px(24.)).justify_center().gap_3();
            for index in 0..length.filter(|len| *len <= 12).unwrap_or(6) {
                dots = dots.child(
                    div()
                        .size(px(9.))
                        .rounded_full()
                        .border_1()
                        .border_color(p.ink)
                        .when(index < entered, |dot| dot.bg(p.ink)),
                );
            }
            if !auto && entered > 6 {
                dots = dots.child(self.caption(format!("+{}", entered - 6)));
            }
            fields = fields.child(self.caption(prompt).text_center()).child(dots);
        } else {
            fields = fields
                .child(Input::new(&self.secret).mask_toggle())
                .when(first, |f| {
                    f.child(Input::new(&self.form).mask_toggle()).child(
                        self.caption(self.t(
                            "Co najmniej 8 znaków. Hasła nie można odzyskać.",
                            "At least 8 characters. Passwords cannot be recovered.",
                        ))
                        .text_center(),
                    )
                });
        }
        if let Some((message, start)) = self.vault_entry.error {
            let t = start.elapsed().as_secs_f32() / 0.24;
            if t < 1. && !cx.reduce_motion() {
                w.request_animation_frame();
                fields = fields
                    .relative()
                    .left(px((t * std::f32::consts::TAU * 3.).sin() * (1. - t) * 7.));
            }
            feedback = feedback.child(self.caption(message).text_color(c.red));
        } else if checking {
            feedback = feedback.child(self.caption(self.t("Odblokowywanie…", "Unlocking…")));
        } else if first && pin_mode {
            feedback = feedback.child(
                self.caption(self.t("PIN-u nie można odzyskać.", "PINs cannot be recovered.")),
            );
        }
        contents = contents.child(fields);
        if pin_mode {
            let mut keypad = col().w(px(246.)).max_w_full().mx_auto().gap_2();
            for digits in [
                ["1", "2", "3"],
                ["4", "5", "6"],
                ["7", "8", "9"],
                ["", "0", "⌫"],
            ] {
                let mut keys = row().gap_2();
                for digit in digits {
                    if digit.is_empty() {
                        keys = keys.child(div().flex_1());
                        continue;
                    }
                    let value = digit.chars().next().filter(char::is_ascii_digit);
                    keys = keys.child(
                        btn(cx, digit, digit, move |s, w, cx| {
                            if value.is_some() || !s.vault_entry.pin.is_empty() {
                                s.vault_digit(value, w, cx);
                            }
                        })
                        .flex_1()
                        .h(px(42.))
                        .px_0()
                        .rounded_full()
                        .bg(c.wash)
                        .text_size(px(20.))
                        .when(value.is_none() && entered == 0, |key| {
                            key.opacity(0.45).cursor_default()
                        }),
                    );
                }
                keypad = keypad.child(keys);
            }
            contents = contents.child(keypad);
        }
        let mut modes = row().gap_1().p_1().rounded_xl().bg(c.wash);
        for (pin, label) in [(false, self.t("Hasło", "Password")), (true, "PIN")] {
            modes = modes.child(
                btn(cx, label, label, move |s, w, cx| {
                    if s.vault_entry.pin_mode != pin {
                        s.vault_method(pin, w, cx);
                    }
                })
                .flex_1()
                .rounded_lg()
                .when(pin == pin_mode, |b| b.bg(c.paper).text_color(p.ink)),
            );
        }
        col()
            .w_full()
            .items_center()
            .gap_3()
            .child(
                row()
                    .justify_center()
                    .size(px(62.))
                    .rounded(px(23.))
                    .bg(p.badge)
                    .child(lock_mark(32., p.ink, 0.)),
            )
            .child(
                div()
                    .text_size(px(21.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_center()
                    .child(if first {
                        self.t("Chroń prywatne notatki", "Protect private notes")
                    } else {
                        self.t("Odblokuj prywatne notatki", "Unlock private notes")
                    }),
            )
            .children(
                self.active()
                    .map(|b| self.caption(b.name.clone()).text_center()),
            )
            .child(modes.w_full())
            .child(contents.child(feedback))
            .when(!pin_mode || !auto, |dialog| {
                dialog.child(
                    self.strong(btn(
                        cx,
                        "vault-submit",
                        if first {
                            self.t("Ustaw i odblokuj", "Set and unlock")
                        } else {
                            self.t("Odblokuj", "Unlock")
                        },
                        |s, w, cx| s.submit_vault(w, cx),
                    ))
                    .w_full()
                    .when(pin_mode && entered < length.unwrap_or(6), |b| {
                        b.opacity(0.45).cursor_default()
                    }),
                )
            })
    }
}
