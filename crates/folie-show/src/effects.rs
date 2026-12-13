//! Effets : un ou plusieurs attributs qui oscillent entre deux valeurs, avec
//! un décalage de phase réparti sur les fixtures (éventail, ailes, blocs).
//! Un effet peut aussi enchaîner des pas (presets ou valeurs), comme les phasers de
//! grandMA3 : un chenillard de couleurs entre presets en un seul effet.

use folie_fixture::{Attribute, FeatureGroup, Target};

use crate::spreading::{MAX_WINGS, Shape, Spreading};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Waveform {
    Sine,
    RampUp,
    RampDown,
    Square,
    Triangle,
    Random,
}

impl Waveform {
    pub const ALL: [Waveform; 6] = [Self::Sine, Self::RampUp, Self::RampDown, Self::Square, Self::Triangle, Self::Random];

    pub fn key(self) -> &'static str {
        match self {
            Self::Sine => "sine",
            Self::RampUp => "ramp_up",
            Self::RampDown => "ramp_down",
            Self::Square => "square",
            Self::Triangle => "triangle",
            Self::Random => "random",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.key() == key)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sine => "Sinus",
            Self::RampUp => "Rampe montante",
            Self::RampDown => "Rampe descendante",
            Self::Square => "Carré",
            Self::Triangle => "Triangle",
            Self::Random => "Aléatoire",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EffectRate {
    /// Cycles par seconde.
    Hz(f32),
    /// Durée d'un cycle en temps, calée sur le tempo du show.
    Beats(f32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct EffectLine {
    pub attribute: Attribute,
    pub waveform: Waveform,
    /// Valeur basse, en pourcentage.
    pub low: f32,
    /// Valeur haute, en pourcentage.
    pub high: f32,
    /// Décalage propre à la ligne, en degrés (ex. tilt à 90° du pan pour un cercle).
    pub phase: f32,
    /// Relatif : `low` et `high` sont des écarts (−100 à +100 %) autour de la valeur en cours.
    pub relative: bool,
    /// Part du cycle où un carré est allumé, en pourcentage (rapport cyclique).
    pub duty: f32,
}

/// Un pas d'effet : l'état que les cibles atteignent à ce moment du cycle.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Un preset du show, en référence vivante : le modifier modifie l'effet.
    Preset(FeatureGroup, u32),
    /// Des valeurs par attribut, en pourcentage, les mêmes pour toutes les cibles.
    Values(Vec<(Attribute, f32)>),
}

/// Transition par défaut entre deux pas, en pourcentage du pas.
pub const DEFAULT_TRANSITION: f32 = 100.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Effect {
    pub name: String,
    pub rate: EffectRate,
    pub lines: Vec<EffectLine>,
    /// Décalage réparti sur les fixtures, en degrés : 0 = toutes ensemble,
    /// 360 = une vague qui parcourt la sélection.
    pub spread: f32,
    /// Forme de l'éventail (Fan) : linéaire, inversé, depuis ou vers le centre, hasard.
    pub fan: Shape,
    /// L'éventail est reflété en miroir sur ce nombre d'ailes.
    pub wings: u32,
    /// Nombre de fixtures consécutives qui partagent la même phase.
    pub blocks: u32,
    /// Fixtures concernées, dans l'ordre de sélection.
    pub targets: Vec<Target>,
    /// Secondes pour que l'effet grandisse à son lancement (0 : d'un coup).
    pub fade_in: f32,
    /// Secondes pour qu'il s'efface à son arrêt (0 : il coupe net).
    pub fade_out: f32,
    /// Pas joués l'un après l'autre sur un cycle, en plus des lignes d'onde.
    pub steps: Vec<Step>,
    /// Part de chaque pas passée à glisser depuis le précédent, en pourcentage :
    /// 0 saute d'un pas à l'autre, 100 glisse sans jamais s'arrêter.
    pub transition: f32,
    /// Glissé arrondi entre les pas : quatre positions en carré tracent un cercle.
    pub curve: bool,
}

impl Effect {
    /// Décalage de phase (0 à 1) de la n-ième cible. Sur une aile de n fixtures, l'éventail
    /// s'arrête à (n - 1) / n de `spread` : à 360°, une vague qui boucle sans doublon.
    pub fn phase_of(&self, index: usize) -> f32 {
        let count = self.targets.len().max(1);
        let blocks = self.blocks.max(1) as usize;
        let (group, groups) = (index / blocks, count.div_ceil(blocks));
        let wings = self.wings.clamp(1, MAX_WINGS as u32) as u8;
        let (t, per_wing) = Spreading { shape: self.fan, wings, seed: EFFECT_SEED }.place(group, groups);
        self.spread / 360.0 * t * (per_wing - 1) as f32 / per_wing as f32
    }
}

/// Tirage du hasard des effets : fixe, pour qu'un effet rejoue toujours le même ordre.
const EFFECT_SEED: u64 = 0xeff3c7;

/// Rapport cyclique d'un carré : allumé la moitié du cycle.
pub const DEFAULT_DUTY: f32 = 50.0;

fn line(attribute: Attribute, waveform: Waveform, low: f32, high: f32, phase: f32) -> EffectLine {
    EffectLine { attribute, waveform, low, high, phase, relative: false, duty: DEFAULT_DUTY }
}

/// Ligne relative : de `low` à `high` (en %) autour de la valeur en cours.
fn around(attribute: Attribute, waveform: Waveform, low: f32, high: f32, phase: f32) -> EffectLine {
    EffectLine { relative: true, ..line(attribute, waveform, low, high, phase) }
}

/// Effets modèles proposés dans la fenêtre Effets : `Effect 1` à `Effect 6`.
pub fn templates() -> Vec<Effect> {
    let effect = |name: &str, rate, spread, lines| Effect {
        name: name.into(),
        rate,
        lines,
        spread,
        fan: Shape::Linear,
        wings: 1,
        blocks: 1,
        targets: Vec::new(),
        fade_in: 0.0,
        fade_out: 0.0,
        steps: Vec::new(),
        transition: DEFAULT_TRANSITION,
        curve: false,
    };
    let color = |c: &str| Attribute::ColorMix(c.into());
    let rgb = |r: f32, g: f32, b: f32| Step::Values(vec![(color("Red"), r), (color("Green"), g), (color("Blue"), b)]);
    vec![
        effect("Sinus dimmer", EffectRate::Beats(4.0), 0.0, vec![line(Attribute::Dimmer, Waveform::Sine, 0.0, 100.0, 0.0)]),
        effect("Chenillard", EffectRate::Beats(1.0), 360.0, vec![line(Attribute::Dimmer, Waveform::Square, 0.0, 100.0, 0.0)]),
        effect("Vague", EffectRate::Beats(4.0), 360.0, vec![line(Attribute::Dimmer, Waveform::Sine, 0.0, 100.0, 0.0)]),
        effect(
            "Cercle",
            EffectRate::Beats(4.0),
            0.0,
            // Autour de la position en cours, comme sur grandMA2.
            vec![
                around(Attribute::Pan, Waveform::Sine, -10.0, 10.0, 0.0),
                around(Attribute::Tilt, Waveform::Sine, -10.0, 10.0, 90.0),
            ],
        ),
        effect(
            "Arc-en-ciel",
            EffectRate::Beats(8.0),
            0.0,
            vec![
                line(color("Red"), Waveform::Sine, 0.0, 100.0, 0.0),
                line(color("Green"), Waveform::Sine, 0.0, 100.0, 120.0),
                line(color("Blue"), Waveform::Sine, 0.0, 100.0, 240.0),
            ],
        ),
        effect("Pulse", EffectRate::Beats(1.0), 0.0, vec![line(Attribute::Dimmer, Waveform::RampDown, 0.0, 100.0, 0.0)]),
        effect("Scintillement", EffectRate::Hz(8.0), 0.0, vec![line(Attribute::Dimmer, Waveform::Random, 40.0, 100.0, 0.0)]),
        Effect {
            steps: vec![rgb(100.0, 0.0, 0.0), rgb(0.0, 100.0, 0.0), rgb(0.0, 0.0, 100.0)],
            transition: 30.0,
            // Une vague de couleurs qui parcourt la sélection.
            ..effect("Pas couleurs", EffectRate::Beats(4.0), 360.0, Vec::new())
        },
        // Vide : on y ajoute ses positions avec `Step`, et la courbe passe par elles.
        Effect { curve: true, ..effect("Parcours", EffectRate::Beats(4.0), 0.0, Vec::new()) },
    ]
}

// --- Format de fichier ---------------------------------------------------

#[derive(Serialize, Deserialize)]
pub(crate) struct EffectEntry {
    name: String,
    /// {"hz": 1.0} ou {"beats": 4.0}
    rate: RateEntry,
    lines: Vec<LineEntry>,
    spread: f32,
    /// Forme de l'éventail, numéro de `Fan` (1 : linéaire, omis).
    #[serde(default = "linear_fan", skip_serializing_if = "is_linear_fan")]
    fan: u32,
    wings: u32,
    blocks: u32,
    targets: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    fade_in: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    fade_out: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    steps: Vec<StepEntry>,
    #[serde(default = "default_transition", skip_serializing_if = "is_default_transition")]
    transition: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    curve: bool,
}

/// {"preset": "color.3"} ou {"values": {"color_mix:Red": 100.0}}.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum StepEntry {
    Preset(String),
    Values(Vec<(String, f32)>),
}

impl StepEntry {
    fn from_step(step: &Step) -> Self {
        match step {
            Step::Preset(family, number) => Self::Preset(format!("{}.{number}", family.key())),
            Step::Values(values) => Self::Values(values.iter().map(|(a, v)| (a.key(), *v)).collect()),
        }
    }

    fn into_step(self) -> Option<Step> {
        match self {
            Self::Preset(text) => {
                let (family, number) = text.split_once('.')?;
                Some(Step::Preset(FeatureGroup::from_key(family)?, number.parse().ok()?))
            }
            Self::Values(values) => {
                let values: Vec<(Attribute, f32)> =
                    values.into_iter().filter_map(|(a, v)| Some((Attribute::from_key(&a)?, v.clamp(0.0, 100.0)))).collect();
                (!values.is_empty()).then_some(Step::Values(values))
            }
        }
    }
}

fn default_transition() -> f32 {
    DEFAULT_TRANSITION
}

fn is_default_transition(transition: &f32) -> bool {
    *transition == DEFAULT_TRANSITION
}

fn linear_fan() -> u32 {
    1
}

fn is_linear_fan(fan: &u32) -> bool {
    *fan == 1
}

fn is_zero(seconds: &f32) -> bool {
    *seconds == 0.0
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RateEntry {
    Hz(f32),
    Beats(f32),
}

#[derive(Serialize, Deserialize)]
struct LineEntry {
    attribute: String,
    waveform: String,
    low: f32,
    high: f32,
    phase: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    relative: bool,
    #[serde(default = "default_duty", skip_serializing_if = "is_default_duty")]
    duty: f32,
}

fn default_duty() -> f32 {
    DEFAULT_DUTY
}

fn is_default_duty(duty: &f32) -> bool {
    *duty == DEFAULT_DUTY
}

impl EffectEntry {
    pub(crate) fn from_effect(effect: &Effect) -> Self {
        Self {
            name: effect.name.clone(),
            rate: match effect.rate {
                EffectRate::Hz(hz) => RateEntry::Hz(hz),
                EffectRate::Beats(beats) => RateEntry::Beats(beats),
            },
            lines: effect
                .lines
                .iter()
                .map(|l| LineEntry {
                    attribute: l.attribute.key(),
                    waveform: l.waveform.key().into(),
                    low: l.low,
                    high: l.high,
                    phase: l.phase,
                    relative: l.relative,
                    duty: l.duty,
                })
                .collect(),
            spread: effect.spread,
            fan: effect.fan.number(),
            wings: effect.wings,
            blocks: effect.blocks,
            targets: effect.targets.iter().map(Target::to_string).collect(),
            fade_in: effect.fade_in,
            fade_out: effect.fade_out,
            steps: effect.steps.iter().map(StepEntry::from_step).collect(),
            transition: effect.transition,
            curve: effect.curve,
        }
    }

    /// Les lignes et cibles illisibles sont écartées ; `None` s'il ne reste rien.
    pub(crate) fn into_effect(self, keep: impl Fn(Target) -> bool) -> Option<Effect> {
        self.build(keep, true)
    }

    /// Effet du pool : sans cibles, il est relancé sur la sélection du moment.
    pub(crate) fn into_template(self) -> Option<Effect> {
        self.build(|_| false, false)
    }

    fn build(self, keep: impl Fn(Target) -> bool, needs_targets: bool) -> Option<Effect> {
        let lines: Vec<EffectLine> = self
            .lines
            .into_iter()
            .filter_map(|l| {
                let range = if l.relative { -100.0..=100.0 } else { 0.0..=100.0 };
                Some(EffectLine {
                    attribute: Attribute::from_key(&l.attribute)?,
                    waveform: Waveform::from_key(&l.waveform)?,
                    low: l.low.clamp(*range.start(), *range.end()),
                    high: l.high.clamp(*range.start(), *range.end()),
                    phase: l.phase,
                    relative: l.relative,
                    duty: l.duty.clamp(1.0, 99.0),
                })
            })
            .collect();
        let targets: Vec<Target> = self.targets.iter().filter_map(|t| t.parse().ok()).filter(|t| keep(*t)).collect();
        let steps: Vec<Step> = self.steps.into_iter().filter_map(StepEntry::into_step).collect();
        let playable = !lines.is_empty() || steps.len() >= 2;
        (playable && (!needs_targets || !targets.is_empty())).then(|| Effect {
            name: self.name,
            rate: match self.rate {
                RateEntry::Hz(hz) => EffectRate::Hz(hz),
                RateEntry::Beats(beats) => EffectRate::Beats(beats),
            },
            lines,
            spread: self.spread,
            fan: Shape::from_number(self.fan).unwrap_or_default(),
            wings: self.wings.max(1),
            blocks: self.blocks.max(1),
            targets,
            fade_in: self.fade_in.clamp(0.0, 3600.0),
            fade_out: self.fade_out.clamp(0.0, 3600.0),
            steps,
            transition: self.transition.clamp(0.0, 100.0),
            curve: self.curve,
        })
    }
}

#[cfg(test)]
mod tests {
    use folie_fixture::FixtureId;

    use super::*;

    fn with_targets(n: u32, spread: f32, wings: u32, blocks: u32) -> Effect {
        let mut effect = templates()[2].clone();
        effect.targets = (1..=n).map(|i| Target::whole(FixtureId(i))).collect();
        effect.spread = spread;
        effect.wings = wings;
        effect.blocks = blocks;
        effect
    }

    #[test]
    fn spread_wings_and_blocks() {
        let phases = |e: &Effect| (0..e.targets.len()).map(|i| e.phase_of(i)).collect::<Vec<_>>();
        assert_eq!(phases(&with_targets(4, 360.0, 1, 1)), [0.0, 0.25, 0.5, 0.75]);
        assert_eq!(phases(&with_targets(4, 0.0, 1, 1)), [0.0; 4]);
        // Deux ailes : le centre et les bords se répondent en miroir.
        assert_eq!(phases(&with_targets(4, 360.0, 2, 1)), [0.0, 0.5, 0.5, 0.0]);
        // Blocs de 2 : les fixtures vont par paires.
        assert_eq!(phases(&with_targets(4, 360.0, 1, 2)), [0.0, 0.0, 0.5, 0.5]);
        // Fan : inversé, depuis et vers le centre.
        let fanned = |fan| Effect { fan, ..with_targets(5, 360.0, 1, 1) };
        assert_eq!(phases(&fanned(Shape::Reverse)), [0.8, 0.6, 0.4, 0.2, 0.0]);
        assert_eq!(phases(&fanned(Shape::FromCenter)), [0.8, 0.4, 0.0, 0.4, 0.8]);
        assert_eq!(phases(&fanned(Shape::ToCenter)), [0.0, 0.4, 0.8, 0.4, 0.0]);
        let random = phases(&fanned(Shape::Random));
        assert_eq!(random, phases(&fanned(Shape::Random)), "le hasard d'un effet est toujours le même");
    }

    #[test]
    fn file_round_trip() {
        let steps = vec![Step::Preset(FeatureGroup::Color, 3), Step::Values(vec![(Attribute::Dimmer, 40.0)])];
        let effect = Effect { fan: Shape::ToCenter, steps, transition: 25.0, curve: true, ..with_targets(3, 180.0, 1, 1) };
        let json = serde_json::to_string(&EffectEntry::from_effect(&effect)).unwrap();
        let entry: EffectEntry = serde_json::from_str(&json).unwrap();
        assert_eq!(entry.into_effect(|_| true), Some(effect.clone()));
        let entry: EffectEntry = serde_json::from_str(&json).unwrap();
        assert_eq!(entry.into_effect(|_| false), None, "plus aucune cible : l'effet disparaît");
    }
}
