//! Footer download status (React `DownloadStatus.tsx`). "Ready" shows only
//! for a download that finished while the flow was watching.

use gpui::{div, prelude::*, px, AnyElement, App, IntoElement};
use gpui_component::{progress::ProgressCircle, ActiveTheme as _, Icon, IconName, Sizable as _};

use super::super::catalog::{CatalogModel, ModelCatalog};
use super::super::flow::OnboardingFlow;
use super::super::models::{self, DownloadState};
use crate::ui::i18n::{t, t_with};

pub fn download_status(
    flow: &OnboardingFlow,
    catalog: &ModelCatalog,
    model: Option<&CatalogModel>,
    cx: &App,
) -> Option<AnyElement> {
    let theme = cx.theme().clone();
    let model = model?;
    let d = flow.download_state(catalog, Some(model), cx);
    if matches!(
        d,
        DownloadState::Downloading { .. } | DownloadState::Checking
    ) {
        flow.download_seen.set(true);
    }
    if d == DownloadState::None || (d == DownloadState::Ready && !flow.download_seen.get()) {
        return None;
    }
    let name = model.name.as_str();
    let (icon, one, two, tone): (AnyElement, String, Option<String>, _) = match &d {
        DownloadState::Downloading {
            progress,
            eta_seconds,
            downloaded,
            total,
            ..
        } => {
            let size_mb = catalog
                .info_for(model)
                .map(|i| i.size_mb as f64)
                .unwrap_or(0.0);
            let done = models::format_bytes(*downloaded);
            let total = if *total > 0 {
                models::format_bytes(*total)
            } else {
                models::format_size_mb(size_mb)
            };
            let two = match models::time_left(*eta_seconds) {
                Some(time) => t_with(
                    "onboarding.download.progressLeft",
                    &[("done", &done), ("total", &total), ("time", &time)],
                ),
                None => t_with(
                    "onboarding.download.progress",
                    &[("done", &done), ("total", &total)],
                ),
            };
            (
                ProgressCircle::new("dl-ring")
                    .value((*progress * 100.0) as f32)
                    .small()
                    .into_any_element(),
                t_with("onboarding.download.downloading", &[("name", name)]),
                Some(two),
                theme.foreground,
            )
        }
        DownloadState::Checking => (
            ProgressCircle::new("dl-ring")
                .value(100.)
                .small()
                .into_any_element(),
            t_with("onboarding.download.checkingName", &[("name", name)]),
            Some(t("onboarding.download.checkingDetail")),
            theme.foreground,
        ),
        DownloadState::Failed => (
            Icon::new(IconName::TriangleAlert)
                .small()
                .text_color(theme.warning)
                .into_any_element(),
            t_with("onboarding.download.stopped", &[("name", name)]),
            Some(t("onboarding.download.retryDetail")),
            theme.warning,
        ),
        _ => (
            Icon::new(IconName::CircleCheck)
                .small()
                .text_color(theme.success)
                .into_any_element(),
            t_with("onboarding.download.ready", &[("name", name)]),
            None,
            theme.success,
        ),
    };
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(icon)
            .child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(tone)
                            .child(one),
                    )
                    .children(
                        two.map(|s| div().text_xs().text_color(theme.muted_foreground).child(s)),
                    ),
            )
            .into_any_element(),
    )
}
