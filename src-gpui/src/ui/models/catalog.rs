//! Grades, speeds and picks for the model table: a port of the
//! `@handy-computer/models` package's recommendation method (v0.2.3) plus the
//! React `src/lib/models/{catalog,grading}.ts` helpers built on it.
//!
//! Reads the same bundled `catalog.json` as [`crate::catalog`], which keeps its
//! parsed root private; only the display fields (methodology, results,
//! curated flags) are deserialized here.

use std::collections::{HashMap, HashSet};

use once_cell::sync::Lazy;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Root {
    methodology: Methodology,
    language_detector: String,
    models: Vec<CatalogModel>,
    #[serde(default)]
    results: HashMap<String, Results>,
}

#[derive(Deserialize, Clone, Copy)]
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

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CatalogModel {
    pub id: String,
    pub name: String,
    pub repository: String,
    pub languages: Vec<String>,
    pub capabilities: Caps,
    pub quant: String,
    pub role: String,
    #[serde(default)]
    pub curated: bool,
}

#[derive(Deserialize, Debug, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub struct Caps {
    #[serde(default)]
    pub language_detection: bool,
}

#[derive(Deserialize, Default)]
struct Results {
    #[serde(default)]
    accuracy: HashMap<String, Cell>,
    #[serde(default)]
    performance: Performance,
}

#[derive(Deserialize)]
struct Cell {
    error: f64,
}

#[derive(Deserialize, Default)]
struct Performance {
    accelerated: Option<f64>,
    cpu: Option<f64>,
}

static ROOT: Lazy<Root> = Lazy::new(|| {
    serde_json::from_str(include_str!("../../catalog/catalog.json"))
        .expect("bundled catalog.json parses")
});

/// Identities the language detector can name.
static DETECTOR_CODES: Lazy<HashSet<String>> = Lazy::new(|| {
    ROOT.models
        .iter()
        .find(|m| m.id == ROOT.language_detector)
        .map(|m| m.languages.iter().map(|l| language_identity(l)).collect())
        .unwrap_or_default()
});

pub fn methodology() -> Methodology {
    ROOT.methodology
}

/// ASR models in the catalog, keyed by HF repository.
pub fn by_repository(repo: &str) -> Option<&'static CatalogModel> {
    ROOT.models
        .iter()
        .find(|m| m.role == "asr" && m.repository == repo)
}

/// Curated speech models (the only ones ever recommended).
fn curated_asr() -> impl Iterator<Item = &'static CatalogModel> {
    ROOT.models.iter().filter(|m| m.curated && m.role == "asr")
}

// ───────────────────────── languages ─────────────────────────

/// The package's `languageIdentity`: base code, with benchmark aliases.
pub fn language_identity(language: &str) -> String {
    let base = language
        .trim()
        .to_lowercase()
        .split('-')
        .next()
        .unwrap_or_default()
        .to_string();
    match base.as_str() {
        "tl" => "fil".into(),
        "no" => "nb".into(),
        "iw" => "he".into(),
        "jw" => "jv".into(),
        _ => base,
    }
}

fn resolve_model_language<'a>(model: &'a CatalogModel, language: &str) -> Option<&'a str> {
    let wanted = language.trim().to_lowercase();
    model
        .languages
        .iter()
        .find(|c| c.to_lowercase() == wanted)
        .or_else(|| {
            let id = language_identity(language);
            model.languages.iter().find(|c| language_identity(c) == id)
        })
        .map(String::as_str)
}

pub fn model_matches_language(model: &CatalogModel, language: &str) -> bool {
    resolve_model_language(model, language).is_some()
}

fn requires_language_detector(model: &CatalogModel) -> bool {
    !model.capabilities.language_detection
        && model
            .languages
            .iter()
            .map(|l| language_identity(l))
            .collect::<HashSet<_>>()
            .len()
            > 1
}

/// Preferred languages this model hears that the shared detector can't name.
fn undetectable_preferences(model: &CatalogModel, preferred: &[String]) -> usize {
    if !requires_language_detector(model) {
        return 0;
    }
    let mut seen = HashSet::new();
    preferred
        .iter()
        .filter_map(|p| resolve_model_language(model, p))
        .filter(|l| seen.insert(language_identity(l)))
        .filter(|l| !DETECTOR_CODES.contains(&language_identity(l)))
        .count()
}

// ───────────────────────── grades and speed ─────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GradeLetter {
    A,
    B,
    C,
    D,
    F,
    None,
}

impl GradeLetter {
    pub fn as_str(self) -> &'static str {
        match self {
            GradeLetter::A => "A",
            GradeLetter::B => "B",
            GradeLetter::C => "C",
            GradeLetter::D => "D",
            GradeLetter::F => "F",
            GradeLetter::None => "none",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Grade {
    pub letter: GradeLetter,
    /// "A+", "B−"; "—" when the model doesn't speak it, "?" when unmeasured.
    pub label: String,
    pub unsupported: bool,
}

impl Grade {
    fn none(label: &str, unsupported: bool) -> Self {
        Grade {
            letter: GradeLetter::None,
            label: label.into(),
            unsupported,
        }
    }
}

/// Max error % per grade (F beyond D): the package's ACCURACY_CEILINGS.
pub const GRADE_CEILINGS: [(GradeLetter, f64); 4] = [
    (GradeLetter::A, 5.0),
    (GradeLetter::B, 10.0),
    (GradeLetter::C, 20.0),
    (GradeLetter::D, 30.0),
];

/// The package's `accuracyGrade`, with a real minus sign.
pub fn accuracy_grade(error: f64) -> Grade {
    let grade = |letter, label: &str| Grade {
        letter,
        label: label.to_string(),
        unsupported: false,
    };
    if error >= 30.0 {
        return grade(GradeLetter::F, "F");
    }
    if error >= 20.0 {
        return grade(GradeLetter::D, "D");
    }
    let (letter, ceiling) = GRADE_CEILINGS[..3]
        .iter()
        .copied()
        .find(|(_, limit)| error < *limit)
        .unwrap_or((GradeLetter::C, 20.0));
    let step = 2f64.cbrt();
    let modifier = if error < ceiling / (step * step) {
        "+"
    } else if error < ceiling / step {
        ""
    } else {
        "−"
    };
    grade(letter, &format!("{}{modifier}", letter.as_str()))
}

/// Measured word (or character) error for one language, in percent.
pub fn error_for(model: &CatalogModel, language: &str) -> Option<f64> {
    ROOT.results
        .get(&model.id)?
        .accuracy
        .get(&language_identity(language))
        .map(|c| c.error)
}

pub fn grade_for(model: &CatalogModel, language: &str) -> Grade {
    if !model_matches_language(model, language) {
        return Grade::none("—", true);
    }
    match error_for(model, language) {
        Some(e) => accuracy_grade(e),
        None => Grade::none("?", false),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineTier {
    Accelerated,
    Cpu,
}

/// Seconds after a 30-second dictation on this tier (the package's
/// `modelWaitSeconds`).
pub fn wait_for(model: &CatalogModel, tier: MachineTier) -> Option<f64> {
    let perf = &ROOT.results.get(&model.id)?.performance;
    let xrt = match tier {
        MachineTier::Accelerated => perf.accelerated,
        MachineTier::Cpu => perf.cpu,
    }?;
    (xrt != 0.0).then(|| 30.0 / xrt)
}

/// The wait cutoffs, in seconds: four bars under 2s, three under 3.5s, ...
/// (React `SpeedBars.SPEED_CUTOFFS`).
pub const SPEED_CUTOFFS: [f64; 4] = [2.0, 3.5, 7.5, 20.0];

/// How many bars a wait earns (0–4); none for an unmeasured model.
pub fn speed_level(wait: Option<f64>) -> usize {
    wait.map_or(0, |w| SPEED_CUTOFFS.iter().filter(|c| w < **c).count())
}

pub fn geo_mean(xs: &[f64]) -> f64 {
    (xs.iter().map(|x| x.ln()).sum::<f64>() / xs.len() as f64).exp()
}

/// The average error over these languages, when every one is measured.
pub fn average_error(model: &CatalogModel, langs: &[String]) -> Option<f64> {
    let errors: Option<Vec<f64>> = langs.iter().map(|l| error_for(model, l)).collect();
    errors.filter(|e| !e.is_empty()).map(|e| geo_mean(&e))
}

// ───────────────────────── recommendations ─────────────────────────

/// Recommended, Faster, More accurate: always in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PickRole {
    Pick,
    Faster,
    Accurate,
}

impl PickRole {
    /// Key under `modelTable.roles`.
    pub fn key(self) -> &'static str {
        match self {
            PickRole::Pick => "recommended",
            PickRole::Faster => "faster",
            PickRole::Accurate => "accurate",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PackageRole {
    Best,
    Fast,
    Accurate,
}

struct Scored {
    model: &'static CatalogModel,
    error: f64,
    worst_error: f64,
    wait: f64,
    cpu_wait: Option<f64>,
    manual: bool,
    score: f64,
}

fn unique_identities(languages: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in languages.iter().map(|l| language_identity(l)) {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

fn score_models(models: &[&'static CatalogModel], languages: &[String]) -> Vec<Scored> {
    let wanted = unique_identities(languages);
    let m = methodology();
    if wanted.is_empty() {
        return Vec::new();
    }
    models
        .iter()
        .filter(|model| wanted.iter().all(|l| model_matches_language(model, l)))
        .filter_map(|model| {
            let data = ROOT.results.get(&model.id)?;
            let xrt = data.performance.accelerated.filter(|x| *x != 0.0)?;
            let errors: Vec<f64> = wanted
                .iter()
                .map(|l| data.accuracy.get(l).map(|c| c.error))
                .collect::<Option<_>>()?;
            let error = geo_mean(&errors);
            let wait = m.dictation_seconds / xrt;
            let worst_error = errors.iter().copied().fold(f64::MIN, f64::max);
            Some(Scored {
                model,
                error,
                worst_error,
                wait,
                cpu_wait: data
                    .performance
                    .cpu
                    .filter(|x| *x != 0.0)
                    .map(|x| m.dictation_seconds / x),
                manual: wanted.len() > 1 && undetectable_preferences(model, languages) > 0,
                score: error + m.wait_weight * (wait - m.free_wait_seconds).max(0.0),
            })
        })
        .collect()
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

/// The package's `recommendModels` for curated models: each pick with the
/// roles it earned.
fn recommend(languages: &[String]) -> Vec<(&'static CatalogModel, Vec<PackageRole>)> {
    if languages.is_empty() {
        return Vec::new();
    }
    let models: Vec<&'static CatalogModel> = curated_asr().collect();
    let scored = score_models(&models, languages);
    let all = vec![PackageRole::Best, PackageRole::Fast, PackageRole::Accurate];
    if scored.is_empty() {
        let wanted = unique_identities(languages);
        let speaking: Vec<_> = models
            .iter()
            .copied()
            .filter(|m| wanted.iter().all(|l| model_matches_language(m, l)))
            .collect();
        let detecting: Vec<_> = speaking
            .iter()
            .copied()
            .filter(|m| wanted.len() == 1 || undetectable_preferences(m, languages) == 0)
            .collect();
        let mut pool = if detecting.is_empty() {
            speaking
        } else {
            detecting
        };
        let matches = |m: &CatalogModel| {
            wanted
                .iter()
                .filter(|l| model_matches_language(m, l))
                .count()
        };
        pool.sort_by(|a, b| {
            matches(b)
                .cmp(&matches(a))
                .then_with(|| a.name.cmp(&b.name))
        });
        return pool.first().map(|m| vec![(*m, all)]).unwrap_or_default();
    }
    let m = methodology();
    let within_floor: Vec<&Scored> = scored
        .iter()
        .filter(|c| c.worst_error < m.max_language_error_percent)
        .collect();
    let detecting: Vec<&Scored> = within_floor.iter().copied().filter(|c| !c.manual).collect();
    let usable = !within_floor.is_empty();
    let pool: Vec<&Scored> = if !detecting.is_empty() {
        detecting
    } else if usable {
        within_floor
    } else {
        scored.iter().collect()
    };
    let in_budget: Vec<&Scored> = pool
        .iter()
        .copied()
        .filter(|c| c.wait <= m.overall_max_wait_seconds)
        .collect();
    let overall = if usable {
        let src = if in_budget.is_empty() {
            &pool
        } else {
            &in_budget
        };
        lowest(src.iter().copied(), |c| c.score)
    } else {
        lowest(pool.iter().copied(), |c| c.worst_error + c.error / 1000.0)
    };
    let Some(overall) = overall else {
        return Vec::new();
    };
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
                .filter(|c| c.cpu_wait.unwrap_or(f64::MAX) <= m.fast_cpu_max_wait_seconds),
            |c| c.error,
        )
        .or_else(|| {
            lowest(on_cpu.iter().copied(), |c| {
                c.cpu_wait.unwrap_or(f64::MAX) + c.error / 1000.0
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
    let mut out: Vec<(&'static CatalogModel, Vec<PackageRole>)> = Vec::new();
    for (c, role) in [
        (overall, PackageRole::Best),
        (fast, PackageRole::Fast),
        (accurate, PackageRole::Accurate),
    ] {
        if let Some(entry) = out.iter_mut().find(|(m, _)| m.id == c.model.id) {
            entry.1.push(role);
        } else {
            out.push((c.model, vec![role]));
        }
    }
    out
}

/// The package's picks for these languages, one per model, limited to
/// `offered` (React `picksFor`).
pub fn picks_for(
    languages: &[String],
    offered: impl Fn(&CatalogModel) -> bool,
) -> Vec<(&'static CatalogModel, PickRole)> {
    let mut picks: Vec<_> = recommend(languages)
        .into_iter()
        .filter(|(m, _)| offered(m))
        .filter_map(|(m, roles)| {
            let role = [
                (PackageRole::Best, PickRole::Pick),
                (PackageRole::Fast, PickRole::Faster),
                (PackageRole::Accurate, PickRole::Accurate),
            ]
            .into_iter()
            .find(|(p, _)| roles.contains(p))
            .map(|(_, r)| r)?;
            Some((m, role))
        })
        .collect();
    picks.sort_by_key(|(_, r)| *r);
    picks
}

/// The overall fit order of curated, offered models for these languages
/// (React `groupModels` flattened: picks, then others, then partial).
pub fn fit_order(
    languages: &[String],
    tier: MachineTier,
    offered: &[&'static CatalogModel],
    picks: &[(&'static CatalogModel, PickRole)],
) -> HashMap<String, usize> {
    let m = methodology();
    // rankFor: usable models ordered by the package's cost on this tier.
    let mut scored: Vec<(&CatalogModel, f64, f64)> = offered
        .iter()
        .filter(|model| languages.iter().all(|l| model_matches_language(model, l)))
        .filter_map(|model| {
            let errors: Vec<f64> = languages
                .iter()
                .map(|l| error_for(model, l))
                .collect::<Option<_>>()?;
            let wait = wait_for(model, tier)?;
            if errors.is_empty() {
                return None;
            }
            let worst = errors.iter().copied().fold(f64::MIN, f64::max);
            let cost = geo_mean(&errors) + m.wait_weight * (wait - m.free_wait_seconds).max(0.0);
            Some((*model, worst, cost))
        })
        .collect();
    if scored.iter().any(|s| s.1 <= m.max_language_error_percent) {
        scored.retain(|s| s.1 <= m.max_language_error_percent);
    }
    scored.sort_by(|a, b| a.2.total_cmp(&b.2));
    let rank: HashMap<&str, usize> = scored
        .iter()
        .enumerate()
        .map(|(i, s)| (s.0.id.as_str(), i))
        .collect();

    let picked: HashSet<&str> = picks.iter().map(|(m, _)| m.id.as_str()).collect();
    let missing = |model: &CatalogModel| {
        languages
            .iter()
            .filter(|l| !model_matches_language(model, l))
            .count()
    };
    let error = |model: &CatalogModel| average_error(model, languages);
    let score = |model: &CatalogModel| {
        rank.get(model.id.as_str())
            .map(|r| *r as f64)
            .unwrap_or_else(|| 100.0 + error(model).unwrap_or(99.0))
    };
    let mut others: Vec<&CatalogModel> = offered
        .iter()
        .copied()
        .filter(|m| !picked.contains(m.id.as_str()) && missing(m) == 0)
        .collect();
    others.sort_by(|a, b| score(a).total_cmp(&score(b)));
    let mut partial: Vec<&CatalogModel> = offered
        .iter()
        .copied()
        .filter(|m| !picked.contains(m.id.as_str()) && missing(m) > 0)
        .collect();
    partial.sort_by(|a, b| {
        missing(a).cmp(&missing(b)).then_with(|| {
            error(a)
                .unwrap_or(99.0)
                .total_cmp(&error(b).unwrap_or(99.0))
        })
    });
    picks
        .iter()
        .map(|(m, _)| *m)
        .chain(others)
        .chain(partial)
        .enumerate()
        .map(|(i, m)| (m.id.clone(), i))
        .collect()
}

/// Grades models for the user's languages on this machine's tier (React
/// `makeGrading`). Models without a catalog entry are ungraded.
#[derive(Clone)]
pub struct Grading {
    pub langs: Vec<String>,
    pub tier: MachineTier,
    roles: HashMap<String, PickRole>,
}

impl Grading {
    pub fn new(
        langs: Vec<String>,
        tier: MachineTier,
        picks: &[(&'static CatalogModel, PickRole)],
    ) -> Self {
        Self {
            langs,
            tier,
            roles: picks.iter().map(|(m, r)| (m.id.clone(), *r)).collect(),
        }
    }

    pub fn role_of(&self, m: Option<&CatalogModel>) -> Option<PickRole> {
        m.and_then(|m| self.roles.get(&m.id).copied())
    }

    pub fn grade(&self, m: Option<&CatalogModel>, language: &str) -> Grade {
        m.map_or_else(|| Grade::none("?", false), |m| grade_for(m, language))
    }

    /// One grade over all your languages; "—" when it misses one.
    pub fn overall(&self, m: Option<&CatalogModel>) -> Grade {
        let Some(m) = m else {
            return Grade::none("?", false);
        };
        if !self.missing(Some(m)).is_empty() {
            return Grade::none("—", false);
        }
        average_error(m, &self.langs).map_or_else(|| Grade::none("?", false), accuracy_grade)
    }

    pub fn wait(&self, m: Option<&CatalogModel>) -> Option<f64> {
        m.and_then(|m| wait_for(m, self.tier))
    }

    /// Your languages it doesn't hear.
    pub fn missing(&self, m: Option<&CatalogModel>) -> Vec<String> {
        m.map(|m| {
            self.langs
                .iter()
                .filter(|l| !model_matches_language(m, l))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grades_match_the_package() {
        assert_eq!(accuracy_grade(3.0).label, "A+");
        assert_eq!(accuracy_grade(4.5).label, "A−");
        assert_eq!(accuracy_grade(7.0).label, "B");
        assert_eq!(accuracy_grade(25.0).label, "D");
        assert_eq!(accuracy_grade(40.0).label, "F");
    }

    #[test]
    fn english_gets_three_curated_picks() {
        let picks = picks_for(&["en".to_string()], |_| true);
        assert!(!picks.is_empty());
        assert_eq!(picks[0].1, PickRole::Pick);
        assert!(picks.iter().all(|(m, _)| m.curated));
    }

    /// Reference output of `@handy-computer/models@0.2.3` `catalog.recommend`.
    #[test]
    fn recommendations_match_the_package() {
        let cases: &[(&[&str], &[(&str, &[PackageRole])])] = &[
            (
                &["en"],
                &[
                    (
                        "parakeet-unified-en-0.6b",
                        &[PackageRole::Best, PackageRole::Fast],
                    ),
                    ("Qwen3-ASR-1.7B", &[PackageRole::Accurate]),
                ],
            ),
            (
                &["de"],
                &[
                    ("canary-1b-v2", &[PackageRole::Best, PackageRole::Fast]),
                    ("Qwen3-ASR-1.7B", &[PackageRole::Accurate]),
                ],
            ),
            (
                &["zh"],
                &[
                    ("Qwen3-ASR-0.6B", &[PackageRole::Best]),
                    ("Fun-ASR-Nano-2512", &[PackageRole::Fast]),
                    ("Qwen3-ASR-1.7B", &[PackageRole::Accurate]),
                ],
            ),
            (
                &["ja", "en"],
                &[
                    (
                        "Fun-ASR-MLT-Nano-2512",
                        &[PackageRole::Best, PackageRole::Accurate],
                    ),
                    ("Fun-ASR-Nano-2512", &[PackageRole::Fast]),
                ],
            ),
            (
                &["ga", "en"],
                &[(
                    "Fun-ASR-MLT-Nano-2512",
                    &[PackageRole::Best, PackageRole::Fast, PackageRole::Accurate],
                )],
            ),
            (
                &["en", "es", "fr", "de"],
                &[
                    ("parakeet-ultra", &[PackageRole::Best, PackageRole::Fast]),
                    ("Qwen3-ASR-1.7B", &[PackageRole::Accurate]),
                ],
            ),
        ];
        for (langs, want) in cases {
            let langs: Vec<String> = langs.iter().map(|s| s.to_string()).collect();
            let mut got: Vec<(String, Vec<PackageRole>)> = recommend(&langs)
                .into_iter()
                .map(|(m, r)| (m.id.clone(), r))
                .collect();
            let mut want: Vec<(String, Vec<PackageRole>)> = want
                .iter()
                .map(|(id, r)| (id.to_string(), r.to_vec()))
                .collect();
            got.sort_by(|a, b| a.0.cmp(&b.0));
            want.sort_by(|a, b| a.0.cmp(&b.0));
            assert!(
                got == want,
                "{langs:?}: got {:?}",
                got.iter().map(|g| &g.0).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn identities_fold_aliases() {
        assert_eq!(language_identity("no"), "nb");
        assert_eq!(language_identity("en-US"), "en");
    }

    #[test]
    fn speed_levels() {
        assert_eq!(speed_level(None), 0);
        assert_eq!(speed_level(Some(1.0)), 4);
        assert_eq!(speed_level(Some(25.0)), 0);
    }
}
