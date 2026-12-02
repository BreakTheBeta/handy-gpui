//! Post-processing: React `components/settings/post-processing/
//! PostProcessingSettings.tsx` with `PostProcessingSettingsApi/*` (provider,
//! API format, base URL, API key, model with fetch) and the prompts editor.
//!
//! Every write goes through the same `shortcut::*` setter the React
//! settings store called, off the main thread.

use std::collections::{HashMap, HashSet};

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, IntoElement, SharedString, Subscription,
    Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _, DropdownButton},
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    menu::PopupMenuItem,
    notification::Notification,
    searchable_list::SearchableListItem,
    select::{Select, SelectEvent, SelectState},
    ActiveTheme as _, Disableable as _, IconName, IndexPath, Sizable as _, WindowExt as _,
};

use crate::settings::{AppSettings, PostProcessApiFormat};
use crate::shortcut as sc;
use crate::ui::i18n::t;
use crate::ui::state::AppState;
use crate::ui::widgets::{setting_row, settings_group};
use crate::ui::{spawn_backend, spawn_backend_async};

const APPLE_PROVIDER_ID: &str = "apple_intelligence";

/// A select option: value + label (React `DropdownOption`).
#[derive(Clone, Debug, PartialEq)]
pub struct Opt {
    value: SharedString,
    label: SharedString,
}

impl Opt {
    fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

impl SearchableListItem for Opt {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &SharedString {
        &self.value
    }
}

type OptSelect = Entity<SelectState<Vec<Opt>>>;

fn index_of(items: &[Opt], value: &str) -> Option<IndexPath> {
    items
        .iter()
        .position(|o| o.value.as_ref() == value)
        .map(|i| IndexPath::default().row(i))
}

/// What the provider fields were last synced from, so settings reloads only
/// overwrite inputs whose stored value actually changed.
#[derive(Default, PartialEq, Clone)]
struct Synced {
    provider: String,
    base_url: String,
    api_key: String,
    model: String,
    prompt: Option<(String, String, String)>,
    prompt_ids: Vec<(String, String)>,
}

pub struct PostProcessingSettings {
    provider_select: OptSelect,
    format_select: OptSelect,
    base_url: Entity<InputState>,
    api_key: Entity<InputState>,
    model: Entity<InputState>,
    /// Models fetched per provider (React `postProcessModelOptions`).
    model_options: HashMap<String, Vec<String>>,
    /// In-flight update keys, like React's `isUpdating(key)`.
    updating: HashSet<String>,
    apple_unavailable: bool,

    prompt_select: OptSelect,
    creating: bool,
    draft_name: Entity<InputState>,
    draft_text: Entity<TextareaState>,

    synced: Synced,
    /// Current (base URL, model) placeholders.
    placeholders: (String, String),
    pending_notices: Vec<Notification>,
    _subscriptions: Vec<Subscription>,
}

impl PostProcessingSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let s = AppState::settings(cx);
        let provider_items = provider_options(&s);
        let selected = selected_provider_id(&s);
        let provider_index = index_of(&provider_items, &selected);
        let provider_select =
            cx.new(|cx| SelectState::new(provider_items, provider_index, window, cx));
        let format_items = vec![
            Opt::new(
                "openai",
                t("settings.postProcessing.api.apiFormat.options.openai"),
            ),
            Opt::new(
                "anthropic",
                t("settings.postProcessing.api.apiFormat.options.anthropic"),
            ),
        ];
        let format_index = index_of(&format_items, api_format_str(&s));
        let format_select = cx.new(|cx| SelectState::new(format_items, format_index, window, cx));
        let base_url = cx.new(|cx| InputState::new(window, cx));
        let api_key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(t("settings.postProcessing.api.apiKey.placeholder"))
        });
        let model = cx.new(|cx| InputState::new(window, cx));
        let prompt_items = prompt_options(&s);
        let prompt_index = s
            .post_process_selected_prompt_id
            .as_deref()
            .and_then(|id| index_of(&prompt_items, id));
        let prompt_select = cx.new(|cx| SelectState::new(prompt_items, prompt_index, window, cx));
        let draft_name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.postProcessing.prompts.promptLabelPlaceholder"))
        });
        let draft_text = cx.new(|cx| {
            TextareaState::new(window, cx).rows(5).placeholder(t(
                "settings.postProcessing.prompts.promptInstructionsPlaceholder",
            ))
        });

        let subscriptions = vec![
            cx.observe_in(&AppState::global(cx), window, |this, _, window, cx| {
                this.sync(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(
                &provider_select,
                window,
                |this, _, ev: &SelectEvent<Vec<Opt>>, window, cx| {
                    if let SelectEvent::Confirm(Some(v)) = ev {
                        this.select_provider(v.to_string(), window, cx);
                    }
                },
            ),
            cx.subscribe(&format_select, |this, _, ev: &SelectEvent<Vec<Opt>>, cx| {
                if let SelectEvent::Confirm(Some(v)) = ev {
                    let format = if v.as_ref() == "anthropic" {
                        PostProcessApiFormat::Anthropic
                    } else {
                        PostProcessApiFormat::OpenAi
                    };
                    this.change_api_format(format, cx);
                }
            }),
            cx.subscribe(&base_url, |this, input, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let value = input.read(cx).value().to_string();
                    this.change_base_url(value, cx);
                }
            }),
            cx.subscribe(&api_key, |this, input, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let value = input.read(cx).value().to_string();
                    this.change_api_key(value, cx);
                }
            }),
            cx.subscribe(&model, |this, input, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let value = input.read(cx).value().to_string();
                    this.change_model(value, cx);
                }
            }),
            cx.subscribe(&prompt_select, |this, _, ev: &SelectEvent<Vec<Opt>>, cx| {
                if let SelectEvent::Confirm(Some(v)) = ev {
                    let id = v.to_string();
                    AppState::apply(cx, move |app| {
                        sc::set_post_process_selected_prompt(app.clone(), id)
                    });
                    this.creating = false;
                    cx.notify();
                }
            }),
            cx.subscribe(&draft_name, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&draft_text, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];

        let mut this = Self {
            provider_select,
            format_select,
            base_url,
            api_key,
            model,
            model_options: HashMap::new(),
            updating: HashSet::new(),
            apple_unavailable: false,
            prompt_select,
            creating: false,
            draft_name,
            draft_text,
            synced: Synced::default(),
            placeholders: Default::default(),
            pending_notices: Vec::new(),
            _subscriptions: subscriptions,
        };
        this.sync(window, cx);
        this
    }

    /// Mirror settings into the inputs and selects (React reads settings
    /// directly; inputs here own their text, so changed values are pushed).
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = AppState::settings(cx);
        let provider = selected_provider_id(&s);
        let base_url = s
            .post_process_provider(&provider)
            .map(|p| p.base_url.clone())
            .unwrap_or_default();
        let api_key = s
            .post_process_api_keys
            .get(&provider)
            .cloned()
            .unwrap_or_default();
        let model = s
            .post_process_models
            .get(&provider)
            .cloned()
            .unwrap_or_default();
        let prompt = s
            .post_process_selected_prompt_id
            .as_ref()
            .and_then(|id| s.post_process_prompts.iter().find(|p| &p.id == id))
            .map(|p| (p.id.clone(), p.name.clone(), p.prompt.clone()));
        let prompt_ids: Vec<(String, String)> = s
            .post_process_prompts
            .iter()
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        let old = self.synced.clone();

        if old.provider != provider {
            let items = provider_options(&s);
            let ix = index_of(&items, &provider);
            self.provider_select
                .update(cx, |sel, cx| sel.set_selected_index(ix, window, cx));
        }
        let format_items = [("openai"), ("anthropic")];
        let fmt = api_format_str(&s);
        let fix = format_items
            .iter()
            .position(|f| *f == fmt)
            .map(|i| IndexPath::default().row(i));
        self.format_select
            .update(cx, |sel, cx| sel.set_selected_index(fix, window, cx));
        if old.provider != provider || old.base_url != base_url {
            self.base_url
                .update(cx, |i, cx| i.set_value(base_url.clone(), window, cx));
        }
        if old.provider != provider || old.api_key != api_key {
            self.api_key
                .update(cx, |i, cx| i.set_value(api_key.clone(), window, cx));
        }
        if old.provider != provider || old.model != model {
            self.model
                .update(cx, |i, cx| i.set_value(model.clone(), window, cx));
        }
        if old.prompt_ids != prompt_ids
            || old.prompt.as_ref().map(|p| &p.0) != prompt.as_ref().map(|p| &p.0)
        {
            let items = prompt_options(&s);
            let ix = prompt.as_ref().and_then(|p| index_of(&items, &p.0));
            self.prompt_select.update(cx, |sel, cx| {
                sel.set_items(items, window, cx);
                sel.set_selected_index(ix, window, cx);
            });
        }
        // React: while not creating, the drafts follow the selected prompt.
        if !self.creating && old.prompt != prompt {
            let (name, text) = prompt
                .as_ref()
                .map(|p| (p.1.clone(), p.2.clone()))
                .unwrap_or_default();
            self.draft_name
                .update(cx, |i, cx| i.set_value(name, window, cx));
            self.draft_text
                .update(cx, |i, cx| i.set_value(text, window, cx));
        }
        self.synced = Synced {
            provider,
            base_url,
            api_key,
            model,
            prompt,
            prompt_ids,
        };
    }

    fn set_updating(&mut self, key: String, on: bool, cx: &mut Context<Self>) {
        if on {
            self.updating.insert(key);
        } else {
            self.updating.remove(&key);
        }
        cx.notify();
    }

    fn is_updating(&self, key: &str) -> bool {
        self.updating.contains(key)
    }

    /// Run a backend setter with an `updating` key, then reload settings.
    fn update_with_key<F>(&mut self, key: String, f: F, cx: &mut Context<Self>)
    where
        F: FnOnce(&crate::runtime::AppHandle) -> Result<(), String> + Send + 'static,
    {
        self.set_updating(key.clone(), true, cx);
        let this = cx.entity();
        spawn_backend(cx, f, move |result, cx| {
            if let Err(e) = &result {
                log::error!("Failed to update post-processing setting {key}: {e}");
            }
            AppState::reload(cx);
            this.update(cx, |s, cx| s.set_updating(key, false, cx));
        });
    }

    // ───────────────────────── provider API ─────────────────────────

    fn select_provider(
        &mut self,
        provider_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Clear the error on any selection attempt (allows dismissing it).
        self.apple_unavailable = false;
        let s = AppState::settings(cx);
        if provider_id == selected_provider_id(&s) {
            cx.notify();
            return;
        }
        if provider_id == APPLE_PROVIDER_ID {
            let this = cx.entity();
            spawn_backend(
                cx,
                |_| crate::commands::check_apple_intelligence_available(),
                move |available, cx| {
                    if !available {
                        this.update(cx, |s, cx| {
                            s.apple_unavailable = true;
                            cx.notify();
                        });
                    }
                },
            );
        }
        // Clear cached options so the dropdown doesn't show stale models.
        self.model_options.insert(provider_id.clone(), Vec::new());
        let key = "post_process_provider_id".to_string();
        self.set_updating(key.clone(), true, cx);
        let this = cx.entity();
        let id = provider_id.clone();
        spawn_backend(
            cx,
            move |app| sc::set_post_process_provider(app.clone(), id),
            move |result, cx| {
                if let Err(e) = &result {
                    log::error!("Failed to set post-process provider: {e}");
                }
                AppState::reload(cx);
                this.update(cx, |s, cx| {
                    s.set_updating(key, false, cx);
                    // Auto-fetch the new provider's models when it's configured,
                    // so a stale model from another provider doesn't linger.
                    if result.is_ok() && provider_id != APPLE_PROVIDER_ID {
                        let settings = AppState::settings(cx);
                        let has_key = settings
                            .post_process_api_keys
                            .get(&provider_id)
                            .is_some_and(|k| !k.trim().is_empty());
                        let has_url = settings
                            .post_process_provider(&provider_id)
                            .is_some_and(|p| !p.base_url.trim().is_empty());
                        if if provider_id == "custom" {
                            has_url
                        } else {
                            has_key
                        } {
                            s.fetch_models(provider_id, cx);
                        }
                    }
                });
            },
        );
        let _ = window;
    }

    fn change_base_url(&mut self, value: String, cx: &mut Context<Self>) {
        let s = AppState::settings(cx);
        let provider = selected_provider_id(&s);
        if provider != "custom" {
            return;
        }
        let current = s
            .post_process_provider(&provider)
            .map(|p| p.base_url.clone())
            .unwrap_or_default();
        let trimmed = value.trim().to_string();
        if trimmed.is_empty() || trimmed == current {
            return;
        }
        let key = format!("post_process_base_url:{provider}");
        self.set_updating(key.clone(), true, cx);
        let this = cx.entity();
        let id = provider.clone();
        spawn_backend(
            cx,
            move |app| {
                sc::change_post_process_base_url_setting(app.clone(), id.clone(), trimmed)?;
                // The old model is almost certainly wrong for a new endpoint.
                sc::change_post_process_model_setting(app.clone(), id, String::new())
            },
            move |result, cx| {
                match &result {
                    Ok(()) => {}
                    Err(e) => log::error!("Failed to update post-process base URL: {e}"),
                }
                AppState::reload(cx);
                this.update(cx, |s, cx| {
                    if result.is_ok() {
                        s.model_options.insert(provider, Vec::new());
                    }
                    s.set_updating(key, false, cx);
                });
            },
        );
    }

    fn change_api_format(&mut self, format: PostProcessApiFormat, cx: &mut Context<Self>) {
        let s = AppState::settings(cx);
        let provider = selected_provider_id(&s);
        let current = s
            .post_process_provider(&provider)
            .map(|p| p.api_format)
            .unwrap_or_default();
        if current == format {
            return;
        }
        // The format decides the auth headers: listed models may not apply.
        self.model_options.insert(provider.clone(), Vec::new());
        let key = format!("post_process_api_format:{provider}");
        self.update_with_key(
            key,
            move |app| sc::change_post_process_api_format_setting(app.clone(), provider, format),
            cx,
        );
    }

    fn change_api_key(&mut self, value: String, cx: &mut Context<Self>) {
        let s = AppState::settings(cx);
        let provider = selected_provider_id(&s);
        let trimmed = value.trim().to_string();
        if s.post_process_api_keys
            .get(&provider)
            .map(String::as_str)
            .unwrap_or("")
            == trimmed
        {
            return;
        }
        // A new key may list different models: refresh after.
        self.model_options.insert(provider.clone(), Vec::new());
        let key = format!("post_process_api_key:{provider}");
        self.update_with_key(
            key,
            move |app| sc::change_post_process_api_key_setting(app.clone(), provider, trimmed),
            cx,
        );
    }

    fn change_model(&mut self, value: String, cx: &mut Context<Self>) {
        let s = AppState::settings(cx);
        let provider = selected_provider_id(&s);
        let trimmed = value.trim().to_string();
        if s.post_process_models
            .get(&provider)
            .map(String::as_str)
            .unwrap_or("")
            == trimmed
        {
            return;
        }
        let key = format!("post_process_model:{provider}");
        self.update_with_key(
            key,
            move |app| sc::change_post_process_model_setting(app.clone(), provider, trimmed),
            cx,
        );
    }

    fn fetch_models(&mut self, provider: String, cx: &mut Context<Self>) {
        if provider == APPLE_PROVIDER_ID {
            return;
        }
        let key = format!("post_process_models_fetch:{provider}");
        self.set_updating(key.clone(), true, cx);
        let this = cx.entity();
        let id = provider.clone();
        spawn_backend_async(
            cx,
            move |app| async move { sc::fetch_post_process_models(app, id).await },
            move |result, cx| {
                this.update(cx, |s, cx| {
                    match result {
                        Ok(models) => {
                            s.model_options.insert(provider, models);
                        }
                        // Don't cache an empty list on error: let the user retry.
                        Err(e) => {
                            log::error!("Failed to fetch models: {e}");
                            s.pending_notices.push(Notification::error(e));
                        }
                    }
                    s.set_updating(key, false, cx);
                })
            },
        );
    }

    // ───────────────────────── prompts ─────────────────────────

    fn drafts(&self, cx: &App) -> (String, String) {
        (
            self.draft_name.read(cx).value().trim().to_string(),
            self.draft_text.read(cx).value().trim().to_string(),
        )
    }

    fn start_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.creating = true;
        self.draft_name
            .update(cx, |i, cx| i.set_value("", window, cx));
        self.draft_text
            .update(cx, |i, cx| i.set_value("", window, cx));
        cx.notify();
    }

    fn cancel_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.creating = false;
        let (name, text) = self
            .synced
            .prompt
            .as_ref()
            .map(|p| (p.1.clone(), p.2.clone()))
            .unwrap_or_default();
        self.draft_name
            .update(cx, |i, cx| i.set_value(name, window, cx));
        self.draft_text
            .update(cx, |i, cx| i.set_value(text, window, cx));
        cx.notify();
    }

    fn create_prompt(&mut self, cx: &mut Context<Self>) {
        let (name, text) = self.drafts(cx);
        if name.is_empty() || text.is_empty() {
            return;
        }
        let this = cx.entity();
        spawn_backend(
            cx,
            move |app| {
                let prompt = sc::add_post_process_prompt(app.clone(), name, text)?;
                sc::set_post_process_selected_prompt(app.clone(), prompt.id)
            },
            move |result, cx| {
                if let Err(e) = &result {
                    log::error!("Failed to create prompt: {e}");
                }
                this.update(cx, |s, cx| {
                    if result.is_ok() {
                        s.creating = false;
                        // Force the drafts to follow the new selection.
                        s.synced.prompt = None;
                    }
                    cx.notify();
                });
                AppState::reload(cx);
            },
        );
    }

    fn update_prompt(&mut self, cx: &mut Context<Self>) {
        let (name, text) = self.drafts(cx);
        let Some(id) = self.synced.prompt.as_ref().map(|p| p.0.clone()) else {
            return;
        };
        if name.is_empty() || text.is_empty() {
            return;
        }
        AppState::apply(cx, move |app| {
            sc::update_post_process_prompt(app.clone(), id, name, text)
        });
    }

    fn delete_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.synced.prompt.as_ref().map(|p| p.0.clone()) else {
            return;
        };
        self.creating = false;
        AppState::apply(cx, move |app| {
            sc::delete_post_process_prompt(app.clone(), id)
        });
    }

    // ───────────────────────── rendering ─────────────────────────

    fn api_rows(
        &mut self,
        s: &AppSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let provider = selected_provider_id(s);
        let is_apple = provider == APPLE_PROVIDER_ID;
        let is_custom = provider == "custom";
        let theme = cx.theme().clone();
        let mut rows = vec![setting_row(
            t("settings.postProcessing.api.provider.title"),
            Some(t("settings.postProcessing.api.provider.description").into()),
            div().w(px(240.)).child(
                Select::new(&self.provider_select)
                    .id("pp-provider")
                    .disabled(self.is_updating("post_process_provider_id")),
            ),
            cx,
        )];

        if is_apple {
            if self.apple_unavailable {
                rows.push(
                    div()
                        .m_3()
                        .p_3()
                        .rounded(px(6.))
                        .bg(theme.danger.opacity(0.1))
                        .text_sm()
                        .text_color(theme.danger)
                        .child(t(
                            "settings.postProcessing.api.appleIntelligence.unavailable",
                        ))
                        .into_any_element(),
                );
            }
            return rows;
        }

        if is_custom {
            rows.push(setting_row(
                t("settings.postProcessing.api.apiFormat.title"),
                Some(t("settings.postProcessing.api.apiFormat.description").into()),
                div().w(px(280.)).child(
                    Select::new(&self.format_select)
                        .id("pp-format")
                        .disabled(self.is_updating(&format!("post_process_api_format:{provider}"))),
                ),
                cx,
            ));
            let placeholder = if api_format_str(s) == "anthropic" {
                t("settings.postProcessing.api.baseUrl.placeholderAnthropic")
            } else {
                t("settings.postProcessing.api.baseUrl.placeholder")
            };
            if self.placeholders.0 != placeholder {
                self.placeholders.0 = placeholder.clone();
                self.base_url
                    .update(cx, |i, cx| i.set_placeholder(placeholder, window, cx));
            }
            rows.push(setting_row(
                t("settings.postProcessing.api.baseUrl.title"),
                Some(t("settings.postProcessing.api.baseUrl.description").into()),
                div().w(px(320.)).child(
                    Input::new(&self.base_url)
                        .disabled(self.is_updating(&format!("post_process_base_url:{provider}"))),
                ),
                cx,
            ));
        }

        rows.push(setting_row(
            t("settings.postProcessing.api.apiKey.title"),
            Some(t("settings.postProcessing.api.apiKey.description").into()),
            div().w(px(320.)).child(
                Input::new(&self.api_key)
                    .mask_toggle()
                    .disabled(self.is_updating(&format!("post_process_api_key:{provider}"))),
            ),
            cx,
        ));

        // Model: type any id, or pick one the provider listed.
        let model_value = s
            .post_process_models
            .get(&provider)
            .cloned()
            .unwrap_or_default();
        let mut options: Vec<String> = Vec::new();
        for m in self
            .model_options
            .get(&provider)
            .into_iter()
            .flatten()
            .chain(std::iter::once(&model_value))
        {
            let m = m.trim();
            if !m.is_empty() && !options.iter().any(|o| o == m) {
                options.push(m.to_string());
            }
        }
        let placeholder = if options.is_empty() {
            t("settings.postProcessing.api.model.placeholderNoOptions")
        } else {
            t("settings.postProcessing.api.model.placeholderWithOptions")
        };
        if self.placeholders.1 != placeholder {
            self.placeholders.1 = placeholder.clone();
            self.model
                .update(cx, |i, cx| i.set_placeholder(placeholder, window, cx));
        }
        let fetching = self.is_updating(&format!("post_process_models_fetch:{provider}"));
        let model_updating = self.is_updating(&format!("post_process_model:{provider}"));
        let this = cx.entity();
        let pick_provider = provider.clone();
        let picker = DropdownButton::new("pp-model-options")
            .button(
                Button::new("pp-model-options-btn")
                    .icon(IconName::ChevronDown)
                    .small(),
            )
            .disabled(options.is_empty() || model_updating)
            .dropdown_menu(move |mut menu, _, _| {
                for option in options.clone() {
                    let this = this.clone();
                    let provider = pick_provider.clone();
                    let checked = option == model_value;
                    menu = menu.item(
                        PopupMenuItem::new(option.clone())
                            .checked(checked)
                            .on_click(move |_, window, cx| {
                                let value = option.clone();
                                this.update(cx, |s, cx| {
                                    s.model
                                        .update(cx, |i, cx| i.set_value(value.clone(), window, cx));
                                    let key = format!("post_process_model:{provider}");
                                    let p = provider.clone();
                                    s.update_with_key(
                                        key,
                                        move |app| {
                                            sc::change_post_process_model_setting(
                                                app.clone(),
                                                p,
                                                value,
                                            )
                                        },
                                        cx,
                                    );
                                });
                            }),
                    );
                }
                menu.max_h(px(320.)).scrollable(true)
            });
        let refresh = Button::new("pp-refresh-models")
            .icon(IconName::RefreshCw)
            .small()
            .loading(fetching)
            .disabled(fetching)
            .tooltip(t("settings.postProcessing.api.model.refreshModels"))
            .on_click(cx.listener(move |this, _, _, cx| {
                let provider = selected_provider_id(&AppState::settings(cx));
                this.fetch_models(provider, cx);
            }));
        let description = if is_custom {
            t("settings.postProcessing.api.model.descriptionCustom")
        } else {
            t("settings.postProcessing.api.model.descriptionDefault")
        };
        rows.push(stacked_row(
            t("settings.postProcessing.api.model.title"),
            description,
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.model).disabled(model_updating)),
                )
                .child(picker)
                .child(refresh)
                .into_any_element(),
            cx,
        ));
        rows
    }

    fn prompts_row(&self, s: &AppSettings, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let has_prompts = !s.post_process_prompts.is_empty();
        let selected = self.synced.prompt.clone();
        let (name, text) = self.drafts(cx);
        let placeholder = if has_prompts {
            t("settings.postProcessing.prompts.selectPrompt")
        } else {
            t("settings.postProcessing.prompts.noPrompts")
        };
        let editor = |cx: &mut Context<Self>| {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(t("settings.postProcessing.prompts.promptLabel")),
                        )
                        .child(Input::new(&self.draft_name)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(t("settings.postProcessing.prompts.promptInstructions")),
                        )
                        .child(Textarea::new(&self.draft_text).h(px(120.)))
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(strip_tags(&t("settings.postProcessing.prompts.promptTip"))),
                        ),
                )
        };

        let mut body = div().flex().flex_col().gap_3().child(
            div()
                .flex()
                .gap_2()
                .min_w_0()
                .child(
                    div().flex_1().min_w_0().child(
                        Select::new(&self.prompt_select)
                            .id("pp-prompt")
                            .placeholder(placeholder)
                            .disabled(self.creating),
                    ),
                )
                .child(
                    Button::new("pp-create-new")
                        .primary()
                        .label(t("settings.postProcessing.prompts.createNew"))
                        .disabled(self.creating)
                        .on_click(cx.listener(|this, _, window, cx| this.start_create(window, cx))),
                ),
        );

        if !self.creating {
            if let Some((_, sel_name, sel_text)) = &selected {
                let dirty = name != *sel_name || text != sel_text.trim();
                body = body.child(editor(cx)).child(
                    div()
                        .flex()
                        .gap_2()
                        .pt_2()
                        .child(
                            Button::new("pp-update")
                                .primary()
                                .label(t("settings.postProcessing.prompts.updatePrompt"))
                                .disabled(name.is_empty() || text.is_empty() || !dirty)
                                .on_click(cx.listener(|this, _, _, cx| this.update_prompt(cx))),
                        )
                        .child(
                            Button::new("pp-delete")
                                .label(t("settings.postProcessing.prompts.deletePrompt"))
                                .disabled(s.post_process_prompts.len() <= 1)
                                .on_click(cx.listener(|this, _, _, cx| this.delete_prompt(cx))),
                        ),
                );
            } else {
                body = body.child(
                    div()
                        .p_3()
                        .rounded(px(6.))
                        .bg(theme.muted)
                        .border_1()
                        .border_color(theme.border)
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(if has_prompts {
                            t("settings.postProcessing.prompts.selectToEdit")
                        } else {
                            t("settings.postProcessing.prompts.createFirst")
                        }),
                );
            }
        } else {
            body = body.child(editor(cx)).child(
                div()
                    .flex()
                    .gap_2()
                    .pt_2()
                    .child(
                        Button::new("pp-create")
                            .primary()
                            .label(t("settings.postProcessing.prompts.createPrompt"))
                            .disabled(name.is_empty() || text.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.create_prompt(cx))),
                    )
                    .child(
                        Button::new("pp-cancel")
                            .label(t("settings.postProcessing.prompts.cancel"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.cancel_create(window, cx)),
                            ),
                    ),
            );
        }

        stacked_row(
            t("settings.postProcessing.prompts.selectedPrompt.title"),
            t("settings.postProcessing.prompts.selectedPrompt.description"),
            body.into_any_element(),
            cx,
        )
    }
}

impl Render for PostProcessingSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for note in self.pending_notices.drain(..) {
            window.push_notification(note, cx);
        }
        let s = AppState::settings(cx);
        let api_rows = self.api_rows(&s, window, cx);
        let prompts = self.prompts_row(&s, cx);
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(settings_group(
                Some(t("settings.postProcessing.hotkey.title").into()),
                vec![shortcut_row(&s, cx)],
                cx,
            ))
            .child(settings_group(
                Some(t("settings.postProcessing.api.title").into()),
                api_rows,
                cx,
            ))
            .child(settings_group(
                Some(t("settings.postProcessing.prompts.title").into()),
                vec![prompts],
                cx,
            ))
    }
}

/// React `ShortcutInput shortcutId="transcribe_with_post_process"`.
///
/// TODO(gpui-port): swap in the shared shortcut recorder once the General
/// section's `ShortcutInput` port lands; this shows the binding read-only.
fn shortcut_row(s: &AppSettings, cx: &App) -> AnyElement {
    let id = "transcribe_with_post_process";
    let binding = s
        .bindings
        .get(id)
        .map(|b| b.current_binding.clone())
        .unwrap_or_default();
    let theme = cx.theme();
    setting_row(
        t(&format!("settings.general.shortcut.bindings.{id}.name")),
        Some(
            t(&format!(
                "settings.general.shortcut.bindings.{id}.description"
            ))
            .into(),
        ),
        div()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .border_1()
            .border_color(theme.border)
            .text_sm()
            .child(if binding.is_empty() {
                t("settings.general.shortcut.none")
            } else {
                binding
            }),
        cx,
    )
}

/// A setting with its control under the title (React `layout="stacked"`).
fn stacked_row(title: String, description: String, control: AnyElement, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(description),
                ),
        )
        .child(control)
        .into_any_element()
}

fn selected_provider_id(s: &AppSettings) -> String {
    if !s.post_process_provider_id.is_empty() {
        return s.post_process_provider_id.clone();
    }
    s.post_process_providers
        .first()
        .map(|p| p.id.clone())
        .unwrap_or_else(|| "openai".into())
}

fn api_format_str(s: &AppSettings) -> &'static str {
    match s
        .post_process_provider(&selected_provider_id(s))
        .map(|p| p.api_format)
        .unwrap_or_default()
    {
        PostProcessApiFormat::OpenAi => "openai",
        PostProcessApiFormat::Anthropic => "anthropic",
    }
}

fn provider_options(s: &AppSettings) -> Vec<Opt> {
    s.post_process_providers
        .iter()
        .map(|p| Opt::new(p.id.clone(), p.label.clone()))
        .collect()
}

fn prompt_options(s: &AppSettings) -> Vec<Opt> {
    s.post_process_prompts
        .iter()
        .map(|p| Opt::new(p.id.clone(), p.name.clone()))
        .collect()
}

/// The `<code>` markup in `promptTip` (React renders it with `<Trans>`).
fn strip_tags(s: &str) -> String {
    s.replace("<code>", "").replace("</code>", "")
}
