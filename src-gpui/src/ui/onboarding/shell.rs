//! The frame every onboarding screen shares (React `OnboardingShell.tsx`:
//! progress dashes, the screen, and a footer with Back, a hint and the
//! primary button), plus small pieces the screens reuse.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, ClickEvent, Hsla, IntoElement, SharedString, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    ActiveTheme as _, Disableable as _, Sizable as _,
};

use crate::ui::i18n::t;

pub type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub fn handler(f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Handler {
    Rc::new(f)
}

#[derive(Default)]
pub struct Shell {
    /// Where this screen is in the flow; no dashes on a standalone screen.
    pub progress: Option<(usize, usize)>,
    /// Top right: Welcome's menu language.
    pub pill: Option<AnyElement>,
    /// The footer's left slot; replaces Back.
    pub left: Option<AnyElement>,
    pub on_back: Option<Handler>,
    pub hint: Option<AnyElement>,
    /// Warnings read as warnings, not hints.
    pub hint_warning: bool,
    pub primary: Option<AnyElement>,
}

impl Shell {
    pub fn render(self, body: impl IntoElement, cx: &App) -> AnyElement {
        let theme = cx.theme().clone();
        let dashes = self.progress.map(|(index, count)| {
            div().flex().gap(px(6.)).children((0..count).map(|i| {
                let (w, color) = if i == index {
                    (28., theme.primary)
                } else if i < index {
                    (14., theme.muted_foreground)
                } else {
                    (14., theme.border)
                };
                div().h(px(4.)).w(px(w)).rounded(px(2.)).bg(color)
            }))
        });
        let left = self.left.or_else(|| {
            self.on_back.map(|back| {
                Button::new("onboarding-back")
                    .ghost()
                    .label(t("onboarding.shell.back"))
                    .on_click(move |e, w, cx| back(e, w, cx))
                    .into_any_element()
            })
        });
        let hint_color = if self.hint_warning {
            theme.warning
        } else {
            theme.muted_foreground
        };
        div()
            .size_full()
            .flex()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                div()
                    .m_auto()
                    .w(px(720.))
                    .h(px(600.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(48.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pl(px(28.))
                            .pr(px(20.))
                            .child(
                                dashes
                                    .map(|d| d.into_any_element())
                                    .unwrap_or_else(|| div().into_any_element()),
                            )
                            .children(self.pill),
                    )
                    .child(div().flex_1().min_w_0().min_h_0().child(body))
                    .child(
                        div()
                            .h(px(76.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .px(px(28.))
                            .child(left.unwrap_or_else(|| div().into_any_element()))
                            .child(
                                div()
                                    .ml_auto()
                                    .min_w_0()
                                    .text_sm()
                                    .text_color(hint_color)
                                    .children(self.hint),
                            )
                            .children(self.primary),
                    ),
            )
            .into_any_element()
    }
}

/// A screen's title and subtitle.
pub fn header(title: impl Into<SharedString>, sub: Option<AnyElement>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .child(
            div()
                .text_size(px(26.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .line_height(px(30.))
                .child(title.into()),
        )
        .when_some(sub, |el, sub| {
            el.child(div().mt_1().text_color(theme.muted_foreground).child(sub))
        })
        .into_any_element()
}

/// Centred screen body: header, a gap, content.
pub fn main_block(header: AnyElement, content: impl IntoElement) -> AnyElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .justify_center()
        .px(px(48.))
        .child(header)
        .child(div().h(px(28.)).flex_none())
        .child(div().w_full().flex().flex_col().child(content))
        .into_any_element()
}

pub fn primary(
    id: &'static str,
    label: impl Into<SharedString>,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    Button::new(id)
        .primary()
        .large()
        .label(label)
        .disabled(disabled)
        .on_click(on_click)
        .into_any_element()
}

pub fn outline(
    id: &'static str,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    Button::new(id)
        .outline()
        .large()
        .label(label)
        .on_click(on_click)
        .into_any_element()
}

/// A text link (React `TextLink`).
pub fn link(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    color: Hsla,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(gpui::ElementId::Name(id.into()))
        .cursor_pointer()
        .underline()
        .text_color(color)
        .child(label.into())
        .on_click(on_click)
        .into_any_element()
}

/// Remove i18next `<0>`, `<b>` etc. markup, keeping the text.
pub fn strip_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for ch in text.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

/// A `<keys/>` sentence with the keys drawn in place.
pub fn with_keys(text: &str, keys: impl Fn() -> AnyElement) -> AnyElement {
    let parts: Vec<&str> = text.split("<keys/>").collect();
    let mut row = div().flex().flex_wrap().items_center().gap_1();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            row = row.child(keys());
        }
        let p = strip_tags(part);
        if !p.trim().is_empty() {
            row = row.child(p);
        }
    }
    row.into_any_element()
}

/// The `<0>…</0> <1>…</1>` parts of a Trans string, in order.
pub fn numbered_parts(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut i = 0;
    loop {
        let open = format!("<{i}>");
        let close = format!("</{i}>");
        let (Some(a), Some(b)) = (text.find(&open), text.find(&close)) else {
            break;
        };
        parts.push(text[a + open.len()..b].to_string());
        i += 1;
    }
    if parts.is_empty() {
        parts.push(strip_tags(text));
    }
    parts
}

/// "⌥ Space" on macOS, "Alt + Space" elsewhere (React `keycapLabels`).
pub fn keycap_labels(binding: &str) -> Vec<String> {
    let mac = cfg!(target_os = "macos");
    binding
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|part| {
            let key = part
                .trim_end_matches("_left")
                .trim_end_matches("_right")
                .to_lowercase();
            let glyph = if mac {
                match key.as_str() {
                    "option" | "alt" => Some("⌥"),
                    "command" | "cmd" | "meta" | "super" => Some("⌘"),
                    "ctrl" | "control" => Some("⌃"),
                    "shift" => Some("⇧"),
                    _ => None,
                }
            } else {
                match key.as_str() {
                    "alt" | "option" => Some("Alt"),
                    "ctrl" | "control" => Some("Ctrl"),
                    "shift" => Some("Shift"),
                    "meta" | "super" | "command" => Some("⊞"),
                    _ => None,
                }
            };
            glyph.map(str::to_string).unwrap_or_else(|| {
                let mut c = key.chars();
                match c.next() {
                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    None => String::new(),
                }
            })
        })
        .collect()
}

/// The shortcut drawn as keycaps.
pub fn keycaps(binding: &str, pressed: bool, cx: &App) -> AnyElement {
    let theme = cx.theme().clone();
    div()
        .flex()
        .gap_1()
        .children(keycap_labels(binding).into_iter().map(move |label| {
            div()
                .px_2()
                .py_0p5()
                .min_w(px(28.))
                .text_center()
                .rounded(px(6.))
                .border_1()
                .border_b_2()
                .border_color(theme.border)
                .bg(if pressed {
                    theme.accent
                } else {
                    theme.secondary
                })
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(label)
        }))
        .into_any_element()
}

/// Languages' English names as a list ("English and Chinese"). The webview
/// used `Intl.ListFormat` in the UI language; GPUI has no ICU, so this is
/// English names joined with commas.
pub fn language_list(codes: &[String]) -> String {
    let names: Vec<String> = codes.iter().map(|c| language_name(c)).collect();
    match names.len() {
        0 => String::new(),
        1 => names[0].clone(),
        _ => {
            let (last, rest) = names.split_last().unwrap();
            format!("{} & {}", rest.join(", "), last)
        }
    }
}

pub fn language_name(code: &str) -> String {
    if code == "zh" {
        return "Mandarin (Chinese)".into();
    }
    crate::languages::language_name(code)
}
