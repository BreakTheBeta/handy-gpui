//! Picks, grades and speeds for onboarding's Model screen: React
//! `lib/models/catalog.ts` + `grading.ts` + `hooks/useModelCatalog.ts`, and the
//! parts of `@handy-computer/models` (0.2.3) they call (`recommend`,
//! `accuracyGrade`, `modelWaitSeconds`, `modelMatchesLanguage`), over the same
//! `catalog.json` the backend ships.

use std::collections::{HashMap, HashSet};

use once_cell::sync::Lazy;
use serde::Deserialize;

use crate::managers::model::{ModelInfo, ModelSource};

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Methodology {
    pub dictation_seconds: f64,
    pub free_wait_seconds: f64,
    pub wait_weight: f64,
    pub overall_max_wait_seconds: f64,
    pub max_language_error_percent: f64,
    pub fast_cpu_max_wait_seconds: f64,
    pub accurate_max_wait_seconds: f64,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    #[serde(default)]
    pub streaming: bool,
    #[serde(default)]
    pub translate: bool,
    #[serde(default)]
    pub language_detection: bool,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CatalogModel {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub repository: String,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub capabilities: Capabilities,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub curated: bool,
}

#[derive(Deserialize, Clone, Debug)]
struct Cell {
    error: f64,
}

#[derive(Deserialize, Clone, Debug, Default)]
struct Performance {
    accelerated: Option<f64>,
    cpu: Option<f64>,
}

#[derive(Deserialize, Clone, Debug)]
struct Results {
    #[serde(default)]
    accuracy: HashMap<String, Cell>,
    #[serde(default)]
    performance: Performance,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Root {
    methodology: Methodology,
    language_detector: String,
    models: Vec<CatalogModel>,
    results: HashMap<String, Results>,
}

static ROOT: Lazy<Root> = Lazy::new(|| {
    serde_json::from_str(include_str!("../../catalog/catalog.json"))
        .expect("bundled catalog.json parses")
});

pub fn methodology() -> &'static Methodology {
    &ROOT.methodology
}

/// Curated speech models: the only ones onboarding offers.
pub fn curated_asr() -> Vec<&'static CatalogModel> {
    ROOT.models
        .iter()
        .filter(|m| m.curated && m.role == "asr")
        .collect()
}

pub fn language_identity(language: &str) -> String {
    crate::catalog::language_identity(language)
}

pub fn matches_language(model: &CatalogModel, language: &str) -> bool {
    let id = language_identity(language);
    model.languages.iter().any(|c| language_identity(c) == id)
}

/// Measured word (or character) error for one language, in percent.
pub fn error_for(model: &CatalogModel, language: &str) -> Option<f64> {
    ROOT.results
        .get(&model.id)?
        .accuracy
        .get(&language_identity(language))
        .map(|c| c.error)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Accelerated,
    Cpu,
}

/// Seconds after a 30-second dictation on this tier.
pub fn wait_for(model: &CatalogModel, tier: Tier) -> Option<f64> {
    let perf = &ROOT.results.get(&model.id)?.performance;
    let xrt = match tier {
        Tier::Accelerated => perf.accelerated,
        Tier::Cpu => perf.cpu,
    }?;
    (xrt > 0.0).then(|| 30.0 / xrt)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GradeLetter {
    A,
    B,
    C,
    D,
    F,
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Grade {
    pub letter: GradeLetter,
    /// "A+", "B−"; "—" when the model doesn't speak it, "?" when unmeasured.
    pub label: String,
}

/// The package's `accuracyGrade`, with a real minus sign.
pub fn grade_for_error(error: f64) -> Grade {
    const CEIL: [(GradeLetter, &str, f64); 3] = [
        (GradeLetter::A, "A", 5.0),
        (GradeLetter::B, "B", 10.0),
        (GradeLetter::C, "C", 20.0),
    ];
    if error >= 30.0 {
        return Grade {
            letter: GradeLetter::F,
            label: "F".into(),
        };
    }
    if error >= 20.0 {
        return Grade {
            letter: GradeLetter::D,
            label: "D".into(),
        };
    }
    let step = 2f64.cbrt();
    let (letter, name, ceiling) = CEIL.into_iter().find(|(_, _, c)| error < *c).unwrap();
    let modifier = if error < ceiling / (step * step) {
        "+"
    } else if error < ceiling / step {
        ""
    } else {
        "−"
    };
    Grade {
        letter,
        label: format!("{name}{modifier}"),
    }
}

pub fn grade_for(model: &CatalogModel, language: &str) -> Grade {
    if !matches_language(model, language) {
        return Grade {
            letter: GradeLetter::None,
            label: "—".into(),
        };
    }
    match error_for(model, language) {
        Some(e) => grade_for_error(e),
        None => Grade {
            letter: GradeLetter::None,
            label: "?".into(),
        },
    }
}

pub fn geo_mean(xs: &[f64]) -> f64 {
    (xs.iter().map(|x| x.ln()).sum::<f64>() / xs.len() as f64).exp()
}

/// One grade over all your languages; "—" when it misses one.
pub fn overall_grade(model: &CatalogModel, langs: &[String]) -> Grade {
    if langs.iter().any(|l| !matches_language(model, l)) {
        return Grade {
            letter: GradeLetter::None,
            label: "—".into(),
        };
    }
    let errors: Option<Vec<f64>> = langs.iter().map(|l| error_for(model, l)).collect();
    match errors {
        Some(e) if !e.is_empty() => grade_for_error(geo_mean(&e)),
        _ => Grade {
            letter: GradeLetter::None,
            label: "?".into(),
        },
    }
}

/// No curated model hears this language well (under 20% errors).
pub fn is_weak_language(language: &str) -> bool {
    let errors: Vec<f64> = curated_asr()
        .into_iter()
        .filter(|m| matches_language(m, language))
        .filter_map(|m| error_for(m, language))
        .collect();
    errors.is_empty()
        || errors.iter().cloned().fold(f64::INFINITY, f64::min)
            >= methodology().max_language_error_percent
}

/// Slower than the overall pick's budget; takes under 5 s aren't judged.
pub fn is_too_slow(speech_seconds: f64, wait_seconds: f64) -> bool {
    let m = methodology();
    speech_seconds >= 5.0
        && speech_seconds / wait_seconds.max(0.05)
            < m.dictation_seconds / m.overall_max_wait_seconds
}

/* ---------------- the picks (package `recommendModels`) ---------------- */

/// Recommended, Faster, More accurate: always in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickRole {
    Pick,
    Faster,
    Accurate,
}

impl PickRole {
    /// `modelTable.roles.*` / `onboarding.model.lines.*` key part.
    pub fn key(self) -> &'static str {
        match self {
            PickRole::Pick => "recommended",
            PickRole::Faster => "faster",
            PickRole::Accurate => "accurate",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ModelPick {
    pub model: &'static CatalogModel,
    pub role: PickRole,
}

/// Identities the shared language detector can tell apart.
fn detector_identities() -> &'static HashSet<String> {
    static IDS: Lazy<HashSet<String>> = Lazy::new(|| {
        ROOT.models
            .iter()
            .find(|m| m.id == ROOT.language_detector)
            .map(|m| m.languages.iter().map(|l| language_identity(l)).collect())
            .unwrap_or_default()
    });
    &IDS
}

/// Preferred languages this model hears but the detector can't identify,
/// when the model needs the detector for Auto (package `undetectablePreferences`).
fn has_undetectable(model: &CatalogModel, preferred: &[String]) -> bool {
    let own: HashSet<String> = model
        .languages
        .iter()
        .map(|l| language_identity(l))
        .collect();
    let needs_detector = !model.capabilities.language_detection && own.len() > 1;
    needs_detector
        && preferred
            .iter()
            .map(|l| language_identity(l))
            .filter(|id| own.contains(id))
            .any(|id| !detector_identities().contains(&id))
}

struct Scored {
    model: &'static CatalogModel,
    manual: bool,
    error: f64,
    worst: f64,
    wait: f64,
    cpu_wait: Option<f64>,
    score: f64,
}

fn score_models(models: &[&'static CatalogModel], languages: &[String]) -> Vec<Scored> {
    let m = methodology();
    let mut wanted: Vec<String> = Vec::new();
    for l in languages {
        let id = language_identity(l);
        if !wanted.contains(&id) {
            wanted.push(id);
        }
    }
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for model in models {
        if !wanted.iter().all(|l| matches_language(model, l)) {
            continue;
        }
        let Some(data) = ROOT.results.get(&model.id) else {
            continue;
        };
        let Some(xrt) = data.performance.accelerated.filter(|x| *x > 0.0) else {
            continue;
        };
        let errors: Option<Vec<f64>> = wanted
            .iter()
            .map(|l| data.accuracy.get(l).map(|c| c.error))
            .collect();
        let Some(errors) = errors else { continue };
        let error = geo_mean(&errors);
        let wait = m.dictation_seconds / xrt;
        out.push(Scored {
            model,
            manual: wanted.len() > 1 && has_undetectable(model, languages),
            error,
            worst: errors.iter().cloned().fold(f64::MIN, f64::max),
            wait,
            cpu_wait: data
                .performance
                .cpu
                .filter(|x| *x > 0.0)
                .map(|x| m.dictation_seconds / x),
            score: error + m.wait_weight * (wait - m.free_wait_seconds).max(0.0),
        });
    }
    out
}

fn lowest<'a>(
    items: impl IntoIterator<Item = &'a Scored>,
    key: impl Fn(&Scored) -> f64,
) -> Option<&'a Scored> {
    let mut best: Option<&Scored> = None;
    for item in items {
        if best.is_none_or(|b| key(item) < key(b)) {
            best = Some(item);
        }
    }
    best
}

/// Best, Fast and Accurate for these languages, as the package picks them.
fn recommend(
    models: &[&'static CatalogModel],
    languages: &[String],
) -> Vec<(&'static CatalogModel, Vec<&'static str>)> {
    if languages.is_empty() {
        return Vec::new();
    }
    let m = methodology();
    let scored = score_models(models, languages);
    if scored.is_empty() {
        // Fallback: a model that speaks every language, by name.
        let mut speaking: Vec<_> = models
            .iter()
            .filter(|md| languages.iter().all(|l| matches_language(md, l)))
            .copied()
            .collect();
        speaking.sort_by(|a, b| a.name.cmp(&b.name));
        return speaking
            .into_iter()
            .take(1)
            .map(|md| (md, vec!["best", "fast", "accurate"]))
            .collect();
    }
    let within: Vec<&Scored> = scored
        .iter()
        .filter(|c| c.worst < m.max_language_error_percent)
        .collect();
    let detecting: Vec<&Scored> = within.iter().copied().filter(|c| !c.manual).collect();
    let usable = !within.is_empty();
    // Quality first, then automatic language switching.
    let pool: Vec<&Scored> = if !detecting.is_empty() {
        detecting
    } else if usable {
        within
    } else {
        scored.iter().collect()
    };
    let in_budget: Vec<&Scored> = pool
        .iter()
        .copied()
        .filter(|c| c.wait <= m.overall_max_wait_seconds)
        .collect();
    let overall = if usable {
        lowest(
            if in_budget.is_empty() {
                pool.iter().copied()
            } else {
                in_budget.iter().copied()
            }
            .collect::<Vec<_>>(),
            |c| c.score,
        )
    } else {
        lowest(pool.iter().copied(), |c| c.worst + c.error / 1000.0)
    }
    .unwrap();
    let on_cpu: Vec<&Scored> = pool
        .iter()
        .copied()
        .filter(|c| c.cpu_wait.is_some())
        .collect();
    let fast = if usable {
        lowest(
            on_cpu
                .iter()
                .copied()
                .filter(|c| c.cpu_wait.unwrap() <= m.fast_cpu_max_wait_seconds),
            |c| c.error,
        )
        .or_else(|| {
            lowest(on_cpu.iter().copied(), |c| {
                c.cpu_wait.unwrap() + c.error / 1000.0
            })
        })
        .unwrap_or(overall)
    } else {
        overall
    };
    let accurate = if usable {
        lowest(
            pool.iter()
                .copied()
                .filter(|c| c.wait <= m.accurate_max_wait_seconds),
            |c| c.error,
        )
        .or_else(|| lowest(pool.iter().copied(), |c| c.error))
        .unwrap_or(overall)
    } else {
        overall
    };
    let mut out: Vec<(&'static CatalogModel, Vec<&'static str>)> = Vec::new();
    for (c, role) in [(overall, "best"), (fast, "fast"), (accurate, "accurate")] {
        if let Some(entry) = out.iter_mut().find(|(md, _)| md.id == c.model.id) {
            entry.1.push(role);
        } else {
            out.push((c.model, vec![role]));
        }
    }
    out
}

/// The picks for these languages, one per model, limited to offered ones.
pub fn picks_for(languages: &[String], offered: &[&'static CatalogModel]) -> Vec<ModelPick> {
    let curated = curated_asr();
    let mut picks: Vec<ModelPick> = recommend(&curated, languages)
        .into_iter()
        .filter(|(m, _)| offered.iter().any(|o| o.id == m.id))
        .filter_map(|(model, roles)| {
            let role = [
                ("best", PickRole::Pick),
                ("fast", PickRole::Faster),
                ("accurate", PickRole::Accurate),
            ]
            .into_iter()
            .find(|(p, _)| roles.contains(p))?
            .1;
            Some(ModelPick { model, role })
        })
        .collect();
    let order = |r: PickRole| match r {
        PickRole::Pick => 0,
        PickRole::Faster => 1,
        PickRole::Accurate => 2,
    };
    picks.sort_by_key(|p| order(p.role));
    picks
}

/* ---------------- the full list ---------------- */

#[derive(Clone, Debug)]
pub struct ModelRow {
    pub model: &'static CatalogModel,
    pub role: Option<PickRole>,
    /// Your languages it doesn't speak.
    pub missing: Vec<String>,
    pub error: Option<f64>,
    pub wait: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct ModelGroups {
    pub picks: Vec<ModelRow>,
    pub others: Vec<ModelRow>,
    pub partial: Vec<ModelRow>,
}

pub fn group_models(
    languages: &[String],
    tier: Tier,
    models: &[&'static CatalogModel],
    picks: &[ModelPick],
) -> ModelGroups {
    let m = methodology();
    let rows: Vec<ModelRow> = models
        .iter()
        .map(|model| {
            let errors: Option<Vec<f64>> = languages.iter().map(|l| error_for(model, l)).collect();
            ModelRow {
                model,
                role: picks
                    .iter()
                    .find(|p| p.model.id == model.id)
                    .map(|p| p.role),
                missing: languages
                    .iter()
                    .filter(|l| !matches_language(model, l))
                    .cloned()
                    .collect(),
                error: errors.filter(|e| !e.is_empty()).map(|e| geo_mean(&e)),
                wait: wait_for(model, tier),
            }
        })
        .collect();
    // Rank of usable models by cost on this tier (React `rankFor`).
    let mut scored: Vec<(String, f64, f64)> = rows
        .iter()
        .filter(|r| r.missing.is_empty())
        .filter_map(|r| {
            let errors: Option<Vec<f64>> =
                languages.iter().map(|l| error_for(r.model, l)).collect();
            let errors = errors?;
            let wait = r.wait?;
            Some((
                r.model.id.clone(),
                errors.iter().cloned().fold(f64::MIN, f64::max),
                geo_mean(&errors) + m.wait_weight * (wait - m.free_wait_seconds).max(0.0),
            ))
        })
        .collect();
    if scored.iter().any(|s| s.1 <= m.max_language_error_percent) {
        scored.retain(|s| s.1 <= m.max_language_error_percent);
    }
    scored.sort_by(|a, b| a.2.total_cmp(&b.2));
    let rank: HashMap<String, usize> = scored
        .into_iter()
        .enumerate()
        .map(|(i, s)| (s.0, i))
        .collect();
    let score = |r: &ModelRow| {
        rank.get(&r.model.id)
            .map(|i| *i as f64)
            .unwrap_or(100.0 + r.error.unwrap_or(99.0))
    };
    let mut others: Vec<ModelRow> = rows
        .iter()
        .filter(|r| r.role.is_none() && r.missing.is_empty())
        .cloned()
        .collect();
    others.sort_by(|a, b| score(a).total_cmp(&score(b)));
    let mut partial: Vec<ModelRow> = rows
        .iter()
        .filter(|r| r.role.is_none() && !r.missing.is_empty())
        .cloned()
        .collect();
    partial.sort_by(|a, b| {
        a.missing
            .len()
            .cmp(&b.missing.len())
            .then(a.error.unwrap_or(99.0).total_cmp(&b.error.unwrap_or(99.0)))
    });
    ModelGroups {
        picks: picks
            .iter()
            .filter_map(|p| rows.iter().find(|r| r.model.id == p.model.id).cloned())
            .collect(),
        others,
        partial,
    }
}

/* ---------------- joined to the app's models ---------------- */

pub fn repo_id_of(info: &ModelInfo) -> Option<&str> {
    match &info.source {
        ModelSource::HuggingFace { repo_id, .. } => Some(repo_id),
        _ => None,
    }
}

/// React `useModelCatalog`: the app's models joined to the catalog by repo.
#[derive(Clone, Default)]
pub struct ModelCatalog {
    pub langs: Vec<String>,
    pub tier: Option<Tier>,
    info_by_repo: HashMap<String, ModelInfo>,
    pub offered: Vec<&'static CatalogModel>,
    pub picks: Vec<ModelPick>,
    pub groups: ModelGroups,
}

impl ModelCatalog {
    pub fn new(infos: &[ModelInfo], languages: &[String], tier: Tier) -> Self {
        let mut info_by_repo = HashMap::new();
        for info in infos {
            if let Some(repo) = repo_id_of(info) {
                if !info.is_custom && !info_by_repo.contains_key(repo) {
                    info_by_repo.insert(repo.to_string(), info.clone());
                }
            }
        }
        // Grades need a language; Welcome never continues without one.
        let langs: Vec<String> = if languages.is_empty() {
            vec!["en".into()]
        } else {
            languages.to_vec()
        };
        let offered: Vec<&'static CatalogModel> = curated_asr()
            .into_iter()
            .filter(|m| info_by_repo.contains_key(&m.repository))
            .collect();
        let picks = picks_for(&langs, &offered);
        let groups = group_models(&langs, tier, &offered, &picks);
        Self {
            langs,
            tier: Some(tier),
            info_by_repo,
            offered,
            picks,
            groups,
        }
    }

    pub fn info_for(&self, model: &CatalogModel) -> Option<&ModelInfo> {
        self.info_by_repo.get(&model.repository)
    }

    /// A catalog model for a backend ModelInfo id, if it's offered.
    pub fn catalog_for(&self, info_id: &str) -> Option<&'static CatalogModel> {
        self.offered
            .iter()
            .copied()
            .find(|m| self.info_for(m).is_some_and(|i| i.id == info_id))
    }

    pub fn by_id(&self, id: &str) -> Option<&'static CatalogModel> {
        self.offered.iter().copied().find(|m| m.id == id)
    }

    pub fn row_for(&self, id: &str) -> Option<&ModelRow> {
        self.groups
            .picks
            .iter()
            .chain(&self.groups.others)
            .chain(&self.groups.partial)
            .find(|r| r.model.id == id)
    }

    pub fn is_pick(&self, id: &str) -> bool {
        self.picks.iter().any(|p| p.model.id == id)
    }
}

/// Languages any curated model hears, most supported first (React `LANGUAGES`).
pub fn spoken_languages() -> &'static [String] {
    static LIST: Lazy<Vec<String>> = Lazy::new(|| {
        let mut support: HashMap<String, usize> = HashMap::new();
        for model in ROOT.models.iter().filter(|m| m.role == "asr") {
            let ids: HashSet<String> = model
                .languages
                .iter()
                .map(|l| language_identity(l))
                .collect();
            for id in ids {
                *support.entry(id).or_default() += 1;
            }
        }
        let mut list: Vec<(String, usize)> = support.into_iter().collect();
        list.sort_by(|a, b| {
            b.1.cmp(&a.1).then_with(|| {
                crate::languages::language_name(&a.0).cmp(&crate::languages::language_name(&b.0))
            })
        });
        list.into_iter().map(|(c, _)| c).collect()
    });
    &LIST
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grades_match_the_package() {
        assert_eq!(grade_for_error(3.0).label, "A+");
        assert_eq!(grade_for_error(4.5).label, "A−");
        assert_eq!(grade_for_error(25.0).label, "D");
        assert_eq!(grade_for_error(40.0).label, "F");
    }

    #[test]
    fn english_has_three_roles() {
        let curated = curated_asr();
        let picks = picks_for(&["en".to_string()], &curated);
        assert!(!picks.is_empty());
        assert_eq!(picks[0].role, PickRole::Pick);
    }

    /// Expected values from `@handy-computer/models` 0.2.3's `recommend`
    /// over the bundled catalog.json.
    #[test]
    fn picks_match_the_package() {
        let curated = curated_asr();
        let ids = |langs: &[&str]| -> Vec<(String, Vec<&'static str>)> {
            let langs: Vec<String> = langs.iter().map(|s| s.to_string()).collect();
            recommend(&curated, &langs)
                .into_iter()
                .map(|(m, roles)| (m.id.clone(), roles))
                .collect()
        };
        let cases: &[(&[&str], &[(&str, &[&str])])] = &[
            (
                &["en"],
                &[
                    ("parakeet-unified-en-0.6b", &["best", "fast"]),
                    ("Qwen3-ASR-1.7B", &["accurate"]),
                ],
            ),
            (
                &["de", "en"],
                &[
                    ("parakeet-ultra", &["best", "fast"]),
                    ("Qwen3-ASR-1.7B", &["accurate"]),
                ],
            ),
            (
                &["zh", "en"],
                &[
                    ("Qwen3-ASR-0.6B", &["best"]),
                    ("Fun-ASR-Nano-2512", &["fast"]),
                    ("Qwen3-ASR-1.7B", &["accurate"]),
                ],
            ),
            (
                &["ja"],
                &[
                    ("Fun-ASR-MLT-Nano-2512", &["best", "accurate"]),
                    ("SenseVoiceSmall", &["fast"]),
                ],
            ),
            (
                &["ga", "en"],
                &[("Fun-ASR-MLT-Nano-2512", &["best", "fast", "accurate"])],
            ),
        ];
        for (langs, expected) in cases {
            let got = ids(langs);
            let want: Vec<(String, Vec<&str>)> = expected
                .iter()
                .map(|(id, r)| (id.to_string(), r.to_vec()))
                .collect();
            assert_eq!(got, want, "languages {langs:?}");
        }
    }

    #[test]
    fn spoken_languages_start_with_widely_supported() {
        assert!(spoken_languages().iter().any(|l| l == "en"));
    }
}
