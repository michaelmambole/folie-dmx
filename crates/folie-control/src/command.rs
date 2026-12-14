//! Langage de commande, sous-ensemble de la syntaxe grandMA2.
//!
//! ```text
//! Fixture 1 Thru 4 At 50        Group 2 At Full        Fixture 5.3
//! Fixture 1 + 3 - 2             Preset 4.1             Store Group 3 "Cour"
//! Store Preset 4.1 "Rouge"      Label Group 3 "Jardin" Delete Preset 4.1
//! Clear                         ClearAll
//! Go   Back   Off               Go Executor 2           Goto Cue 5
//! Store Cue 3 Fade 4 "Entrée"   Delete Cue 3            Executor 2 At 50
//! Effect 2                      Tempo 128
//! Page 2   Page +   Page -       Go Executor 2.5         Fix Executor 3
//! Attribute "Pan" At 50          Fixture 1 At + 10       Block Cue 3
//! Macro 2                        Store Macro 3 "Ballet"  Wait 2 (dans une macro)
//! Fixture 2 Release             Assert Executor 3
//! Osc "Reaper" "/play"           Osc "Reaper" "/marker" 3
//! Blind   Blind Off
//! At Cue 5   At Cue 5 Tracking   At Executor 3 Cue 5   Update   Update Cue 5
//! Sound 3   Sound 3 Off   Sound 3 Off Fade 2   Sound Off
//! Video 2   Video 2 Off Fade 2   Video Off
//! Cue 3 Follow   Cue 3 Wait 2   Cue 3 Go
//! GrandMaster At 80   GrandMaster At + 10
//! Store Cue 5 CueOnly   Update CueOnly   Update Cue 5 CueOnly
//! Copy Cue 3 At 5   Move Cue 3 At 2.5   Copy Cue 3 At 5 Tracking
//! Copy Group 3 At 7   Move Preset 4.1 At 5   Copy Macro 2 At 9   Move Executor 3 At 2.5
//! Update Preset 4.1   Store Preset 4.1 Merge   Store Group 3 Merge
//! Fixture 1 Thru 4 At Preset 4.1 Fade 3   Fixture 1 Thru 4 At Fixture 7   Attribute "Pan" At Fixture 7
//! IfOutput   IfOutput At 50 Thru 75   Group 3 IfOutput Preset 4.1   IfOutput Executor 3   IfProg   IfProg Attribute "Pan"
//! Oops   Highlight   Highlight Off   Next   Previous   All
//! Pause   Pause Executor 3   Fixture 5 Park   Unpark   Unpark All   Speed 2 At 96
//! Fixture 1 Thru 6 At 100 Delay 0 Thru 1   At 50 Fade 3   ProgTime   ProgTime 2   ProgTime Off
//! Fan 3   Fan Off   Wings 2   Wings Off
//! Step   Step Preset 4.1   Step Delete 2   Step Transition 50   Step Off
//! Store Preset 1.5 Fan "Vague"
//! ```
//!
//! Les mots-clés sont insensibles à la casse et s'abrègent tant qu'il n'y a
//! pas d'ambiguïté : `fi 1 th 4 at 50`.

use folie_fixture::{FeatureGroup, FixtureId, Target};
use folie_show::{CueNumber, CueTrigger, MAX_PAGE, SLOTS_PER_PAGE, SPEED_MASTERS};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct SyntaxError(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keyword {
    Fixture,
    Group,
    Preset,
    Thru,
    At,
    Full,
    Clear,
    ClearAll,
    Store,
    Label,
    Delete,
    Cue,
    Executor,
    Go,
    Back,
    Goto,
    Off,
    Fade,
    Effect,
    Tempo,
    All,
    Page,
    Fix,
    Assert,
    Release,
    Block,
    Unblock,
    Attribute,
    Macro,
    Wait,
    Osc,
    Blind,
    Sound,
    Video,
    Update,
    Tracking,
    Follow,
    GrandMaster,
    Oops,
    Highlight,
    Next,
    Previous,
    Copy,
    Move,
    Pause,
    Park,
    Unpark,
    Speed,
    Delay,
    ProgTime,
    Fan,
    Wings,
    Step,
    Transition,
    Fader,
    Dmx,
    Universe,
    Merge,
    IfOutput,
    IfProg,
    CueOnly,
}

/// Abréviations d'usage qui l'emportent sur la règle du préfixe unique.
/// « fi », « p » et « b » restent Fixture, Preset et Back malgré Fix, Page et Block ;
/// « gr » reste Group malgré GrandMaster, qui s'abrège « gm » ; « pa » reste Page malgré
/// Pause et Park ; « de » et « del » restent Delete malgré Delay ; « fa » reste Fade malgré
/// Fan, « w » Wait malgré Wings ; « st » reste Store malgré Step, « tr » Tracking malgré
/// Transition.
pub(crate) const ALIASES: [(&str, Keyword); 21] = [
    ("m", Keyword::Macro),
    ("g", Keyword::Group),
    ("gr", Keyword::Group),
    ("gm", Keyword::GrandMaster),
    ("exec", Keyword::Executor),
    ("t", Keyword::Thru),
    ("eff", Keyword::Effect),
    ("fi", Keyword::Fixture),
    ("p", Keyword::Preset),
    ("pa", Keyword::Page),
    ("b", Keyword::Back),
    ("o", Keyword::Off),
    ("de", Keyword::Delete),
    ("del", Keyword::Delete),
    ("fa", Keyword::Fade),
    ("w", Keyword::Wait),
    ("st", Keyword::Store),
    ("tr", Keyword::Tracking),
    ("ifo", Keyword::IfOutput),
    ("ifp", Keyword::IfProg),
    ("cu", Keyword::Cue),
];

pub(crate) const KEYWORDS: [(&str, Keyword); 61] = [
    ("fixture", Keyword::Fixture),
    ("group", Keyword::Group),
    ("preset", Keyword::Preset),
    ("thru", Keyword::Thru),
    ("at", Keyword::At),
    ("full", Keyword::Full),
    ("clear", Keyword::Clear),
    ("clearall", Keyword::ClearAll),
    ("store", Keyword::Store),
    ("label", Keyword::Label),
    ("delete", Keyword::Delete),
    ("cue", Keyword::Cue),
    ("executor", Keyword::Executor),
    ("go", Keyword::Go),
    ("back", Keyword::Back),
    ("goto", Keyword::Goto),
    ("off", Keyword::Off),
    ("fade", Keyword::Fade),
    ("effect", Keyword::Effect),
    ("tempo", Keyword::Tempo),
    ("all", Keyword::All),
    ("page", Keyword::Page),
    ("fix", Keyword::Fix),
    ("assert", Keyword::Assert),
    ("release", Keyword::Release),
    ("block", Keyword::Block),
    ("unblock", Keyword::Unblock),
    ("attribute", Keyword::Attribute),
    ("macro", Keyword::Macro),
    ("wait", Keyword::Wait),
    ("osc", Keyword::Osc),
    ("blind", Keyword::Blind),
    ("sound", Keyword::Sound),
    ("video", Keyword::Video),
    ("update", Keyword::Update),
    ("tracking", Keyword::Tracking),
    ("follow", Keyword::Follow),
    ("grandmaster", Keyword::GrandMaster),
    ("oops", Keyword::Oops),
    ("highlight", Keyword::Highlight),
    ("next", Keyword::Next),
    ("previous", Keyword::Previous),
    ("copy", Keyword::Copy),
    ("move", Keyword::Move),
    ("pause", Keyword::Pause),
    ("park", Keyword::Park),
    ("unpark", Keyword::Unpark),
    ("speed", Keyword::Speed),
    ("delay", Keyword::Delay),
    ("progtime", Keyword::ProgTime),
    ("fan", Keyword::Fan),
    ("wings", Keyword::Wings),
    ("step", Keyword::Step),
    ("transition", Keyword::Transition),
    ("fader", Keyword::Fader),
    ("dmx", Keyword::Dmx),
    ("universe", Keyword::Universe),
    ("merge", Keyword::Merge),
    ("ifoutput", Keyword::IfOutput),
    ("ifprog", Keyword::IfProg),
    ("cueonly", Keyword::CueOnly),
];

impl Keyword {
    pub fn name(self) -> &'static str {
        match self {
            Self::Fixture => "Fixture",
            Self::Group => "Group",
            Self::Preset => "Preset",
            Self::Thru => "Thru",
            Self::At => "At",
            Self::Full => "Full",
            Self::Clear => "Clear",
            Self::ClearAll => "ClearAll",
            Self::Store => "Store",
            Self::Label => "Label",
            Self::Delete => "Delete",
            Self::Cue => "Cue",
            Self::Executor => "Executor",
            Self::Go => "Go",
            Self::Back => "Back",
            Self::Goto => "Goto",
            Self::Off => "Off",
            Self::Fade => "Fade",
            Self::Effect => "Effect",
            Self::Tempo => "Tempo",
            Self::All => "All",
            Self::Page => "Page",
            Self::Fix => "Fix",
            Self::Assert => "Assert",
            Self::Release => "Release",
            Self::Block => "Block",
            Self::Unblock => "Unblock",
            Self::Attribute => "Attribute",
            Self::Macro => "Macro",
            Self::Wait => "Wait",
            Self::Osc => "Osc",
            Self::Blind => "Blind",
            Self::Sound => "Sound",
            Self::Video => "Video",
            Self::Update => "Update",
            Self::Tracking => "Tracking",
            Self::Follow => "Follow",
            Self::GrandMaster => "GrandMaster",
            Self::Oops => "Oops",
            Self::Highlight => "Highlight",
            Self::Next => "Next",
            Self::Previous => "Previous",
            Self::Copy => "Copy",
            Self::Move => "Move",
            Self::Pause => "Pause",
            Self::Park => "Park",
            Self::Unpark => "Unpark",
            Self::Speed => "Speed",
            Self::Delay => "Delay",
            Self::ProgTime => "ProgTime",
            Self::Fan => "Fan",
            Self::Wings => "Wings",
            Self::Step => "Step",
            Self::Transition => "Transition",
            Self::Fader => "Fader",
            Self::Dmx => "Dmx",
            Self::Universe => "Universe",
            Self::Merge => "Merge",
            Self::IfOutput => "IfOutput",
            Self::IfProg => "IfProg",
            Self::CueOnly => "CueOnly",
        }
    }

    /// Mot exact, sinon préfixe sans ambiguïté.
    pub(crate) fn parse(word: &str) -> Result<Self, SyntaxError> {
        let word = word.to_lowercase();
        if let Some((_, k)) = KEYWORDS.iter().chain(&ALIASES).find(|(name, _)| *name == word) {
            return Ok(*k);
        }
        let candidates: Vec<Keyword> =
            KEYWORDS.iter().filter(|(name, _)| name.starts_with(&word)).map(|(_, k)| *k).collect();
        match candidates.as_slice() {
            [k] => Ok(*k),
            [] => Err(SyntaxError(format!("mot inconnu : « {word} »"))),
            many => {
                let names: Vec<&str> = many.iter().map(|k| k.name()).collect();
                Err(SyntaxError(format!("« {word} » est ambigu : {}", names.join(", "))))
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Keyword(Keyword),
    /// Texte du nombre tel quel : "5", "5.3", "4.1" ou "50.5" selon le contexte.
    Number(String),
    Plus,
    Minus,
    /// `%` après un nombre.
    Percent,
    Text(String),
}

fn tokenize(line: &str) -> Result<Vec<Token>, SyntaxError> {
    let mut tokens = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        match c {
            c if c.is_whitespace() => {
                chars.next();
            }
            '+' => {
                chars.next();
                tokens.push(Token::Plus);
            }
            '-' => {
                chars.next();
                tokens.push(Token::Minus);
            }
            '%' => {
                chars.next();
                tokens.push(Token::Percent);
            }
            '"' => {
                chars.next();
                let text: String = chars.by_ref().take_while(|c| *c != '"').collect();
                tokens.push(Token::Text(text));
            }
            c if c.is_ascii_digit() => {
                let mut number = String::new();
                while let Some(&c) = chars.peek().filter(|c| c.is_ascii_digit() || **c == '.' || **c == ',') {
                    number.push(if c == ',' { '.' } else { c });
                    chars.next();
                }
                tokens.push(Token::Number(number));
            }
            c if c.is_alphabetic() => {
                let mut word = String::new();
                while let Some(&c) = chars.peek().filter(|c| c.is_alphanumeric()) {
                    word.push(c);
                    chars.next();
                }
                tokens.push(Token::Keyword(Keyword::parse(&word)?));
            }
            other => return Err(SyntaxError(format!("caractère inattendu : « {other} »"))),
        }
    }
    Ok(tokens)
}

/// Élément d'une sélection : une cible, une plage, ou le contenu d'un groupe.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Target(Target),
    Range(Target, Target),
    Group(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Selection {
    /// (ajout ?, élément) : `false` pour un élément précédé de `-`.
    pub items: Vec<(bool, Item)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    /// Pourcentage 0 à 100.
    Percent(f32),
    /// `At + 10`, `At - 10` : écart en pourcentage, ajouté à la valeur en cours.
    Relative(f32),
    /// `At 0 Thru 100` : valeurs étalées sur la sélection, dans l'ordre de sélection (Align de
    /// grandMA2). `At 0 Thru 100 Thru 0` : aller-retour, le milieu de la sélection à 100.
    Fan { from: f32, to: f32, back: Option<f32> },
}

impl Value {
    /// Valeur de la cible `index` sur `count` pour un éventail linéaire ; la valeur elle-même sinon.
    pub fn spread(&self, index: usize, count: usize) -> Option<f32> {
        self.at(if count > 1 { index as f32 / (count - 1) as f32 } else { 0.0 })
    }

    /// Valeur à la place `t` (0 à 1) de l'éventail ; la valeur elle-même sinon.
    pub fn at(&self, t: f32) -> Option<f32> {
        let Value::Fan { from, to, back } = *self else {
            return match *self {
                Value::Percent(p) => Some(p),
                _ => None,
            };
        };
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        Some(match back {
            None => lerp(from, to, t),
            Some(_) if t <= 0.5 => lerp(from, to, t * 2.0),
            Some(back) => lerp(to, back, t * 2.0 - 1.0),
        })
    }
}

/// `Fade 2`, `Delay 0 Thru 1`, `Delay 0 Thru 1 Thru 0` : un temps en secondes, ou des
/// temps étalés sur la sélection dans l'ordre de sélection, comme l'éventail des valeurs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Time {
    pub from: f32,
    pub to: Option<f32>,
    pub back: Option<f32>,
}

impl Time {
    /// Temps à la place `t` (0 à 1) de l'éventail.
    pub fn at(&self, t: f32) -> f32 {
        match self.to {
            None => self.from,
            Some(to) => Value::Fan { from: self.from, to, back: self.back }.at(t).unwrap_or(self.from),
        }
    }

    pub fn describe(&self) -> String {
        let s = |v: f32| format!("{v} s");
        match (self.to, self.back) {
            (None, _) => s(self.from),
            (Some(to), None) => format!("de {} à {}", self.from, s(to)),
            (Some(to), Some(back)) => format!("de {} à {} puis {}", self.from, to, s(back)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Object {
    Group(u32),
    Preset(FeatureGroup, u32),
    /// Cue de la séquence de l'executor sélectionné ; sans numéro pour `Store Cue`.
    Cue(Option<CueNumber>),
    Macro(u32),
}

/// Filtre de sélection : `IfOutput …` (ce qui sort) ou `IfProg …` (le programmer).
#[derive(Debug, Clone, PartialEq)]
pub enum Filter {
    Output(OutputFilter),
    Prog(ProgFilter),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OutputFilter {
    /// Intensité au-dessus de 0.
    On,
    /// Intensité dans cette plage, en pourcentage.
    Level { from: f32, to: f32 },
    /// Sortent les valeurs de ce preset.
    Preset(FeatureGroup, u32),
    /// Au moins une valeur vient de cet executor.
    Executor(ExecutorRef),
    /// Changées par cette cue, en cours sur l'executor sélectionné.
    Cue(CueNumber),
    /// Font partie de ce groupe.
    Group(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProgFilter {
    /// Ont des valeurs dans le programmer.
    Any,
    /// Ont ce preset dans le programmer.
    Preset(FeatureGroup, u32),
    /// Ont cet attribut dans le programmer.
    Attribute(String),
    Group(u32),
}

/// Une case que Copy et Move savent copier ou déplacer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Group(u32),
    Preset(FeatureGroup, u32),
    Macro(u32),
    Executor(ExecutorRef),
}

/// Executor désigné en ligne de commande : `3` (page courante) ou `2.3` (page 2, place 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutorRef {
    /// `None` : la page courante, où un executor fixé l'emporte.
    pub page: Option<u32>,
    pub slot: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageMove {
    To(u32),
    Next,
    Previous,
}

/// Valeur d'un message OSC : `3` (entier), `0.5` (réel), `"texte"`.
#[derive(Debug, Clone, PartialEq)]
pub enum OscArg {
    Int(i32),
    Float(f32),
    Text(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Sélection éventuellement suivie d'une valeur de dimmer : `Fixture 1 Thru 4 At 50`.
    /// Avec `Attribute "Pan"`, la valeur vise ce paramètre au lieu du dimmer.
    /// `Fade` et `Delay` donnent aux paramètres visés leurs temps dans le programmer :
    /// ceux de la valeur tapée sur la ligne, sinon tous ceux de la sélection.
    Select { selection: Option<Selection>, attribute: Option<String>, value: Option<Value>, fade: Option<Time>, delay: Option<Time> },
    ApplyPreset(FeatureGroup, u32),
    /// `cue_only` (`Store Cue 5 CueOnly`) : la cue suivante garde ce qu'elle voyait.
    Store { object: Object, name: Option<String>, fade: Option<f32>, cue_only: bool },
    /// `Store Group 3 Merge` : la sélection s'ajoute au groupe. `Store Preset 4.1 Merge` : les
    /// valeurs du programmer s'ajoutent au preset ou y remplacent les leurs.
    /// `Update Preset 4.1` (`only_existing`) : seules les valeurs déjà dans le preset changent.
    Merge { object: Object, only_existing: bool },
    /// `IfOutput`, `Group 3 IfProg Preset 4.1` : garde les fixtures qui passent tous les
    /// filtres, parmi la sélection de la ligne ou, sans, parmi tout le patch.
    Filter { selection: Option<Selection>, filters: Vec<Filter> },
    /// `Fixture 1 Thru 4 At Preset 4.1 Fade 3` : le preset, avec des temps.
    AtPreset { selection: Option<Selection>, family: FeatureGroup, number: u32, fade: Option<Time>, delay: Option<Time> },
    /// `Fixture 1 Thru 4 At Fixture 7`, `Attribute "Pan" At Fixture 7` : les valeurs de la fixture 7.
    AtFixture { selection: Option<Selection>, attribute: Option<String>, source: Target, fade: Option<Time>, delay: Option<Time> },
    Label { object: Object, name: String },
    Delete(Object),
    Clear,
    ClearAll,
    /// `Blind` bascule, `Blind Off` en sort.
    Blind(Option<bool>),
    /// `None` : l'executor sélectionné.
    Go(Option<ExecutorRef>),
    Back(Option<ExecutorRef>),
    Off(Option<ExecutorRef>),
    Goto(CueNumber),
    SelectExecutor(ExecutorRef),
    /// Fader d'un executor, en pourcentage.
    SetFader(ExecutorRef, f32),
    /// Un des faders d'un executor (1 : le principal, 2 et 3 : ceux en plus), en pourcentage.
    SetExecutorFader(ExecutorRef, u32, f32),
    /// Lance un effet modèle sur la sélection.
    ApplyEffect(u32),
    SetTempo(f32),
    /// `Store Executor 3` : le programmer devient la cue suivante de l'executor 3.
    StoreExecutor(ExecutorRef),
    /// `Off All` : tout éteindre, sauf les executors protégés.
    OffAll,
    /// `Page 2`, `Page +`, `Page -` : page d'executors affichée.
    Page(PageMove),
    /// `Fix Executor 3` : fixe l'executor sur toutes les pages, ou le défixe.
    Fix(ExecutorRef),
    /// `Fixture 2 Release` ou `Release` : marque la sélection comme relâchée dans le programmer.
    Release(Option<Selection>),
    /// `Assert Executor 3` : l'executor reprend la main sur ce qu'il tient.
    Assert(Option<ExecutorRef>),
    /// `Block Cue 3` : écrit en dur dans la cue les valeurs qu'elle suit.
    Block(CueNumber),
    /// `Unblock Cue 3` : retire de la cue les valeurs identiques à celles qu'elle suivrait.
    Unblock(CueNumber),
    /// `Macro 2` : lance la macro.
    Macro(u32),
    /// `Wait 2` : pause de 2 secondes, dans une macro.
    Wait(f32),
    /// `Osc "Reaper" "/marker" 3` : message OSC vers une destination nommée du show.
    Osc { destination: String, address: String, args: Vec<OscArg> },
    /// `Sound 3` : lance le son 3 ; `Sound 3 Off Fade 2` l'arrête ; `Sound Off` : tous.
    Sound { number: Option<u32>, stop: Option<f32> },
    /// `Video 2` : projette le clip 2 ; `Video 2 Off Fade 2` l'éteint ; `Video Off` : tous.
    Video { number: Option<u32>, stop: Option<f32> },
    /// `At Cue 5` : les valeurs de la cue entrent dans le programmer (celles de la sélection,
    /// s'il y en a une). `Tracking` : l'état suivi complet plutôt que ses valeurs propres.
    LoadCue { selection: Option<Selection>, executor: Option<ExecutorRef>, cue: CueNumber, tracking: bool },
    /// `Update` : le programmer réécrit la cue chargée (sinon la cue en cours) ;
    /// `Update Cue 5`, `Update Executor 3 Cue 5` la désignent.
    Update { executor: Option<ExecutorRef>, cue: Option<CueNumber>, cue_only: bool },
    /// `Cue 3 Follow`, `Cue 3 Wait 2`, `Cue 3 Go` : départ de la cue après la précédente.
    Trigger(CueNumber, CueTrigger),
    /// `GrandMaster At 80`, `GrandMaster At + 10` : le fader général d'intensité.
    GrandMaster(Value),
    /// `Oops` : annule la dernière opération de programmation.
    Oops,
    /// `Highlight` bascule, `Highlight Off` l'éteint.
    Highlight(Option<bool>),
    /// `Next`, `Previous` : parcourt la sélection fixture par fixture.
    Next,
    Previous,
    /// `All` : rend la sélection entière après Next et Previous.
    All,
    /// `Copy Cue 3 At 5` : la cue 5 prend l'aspect de la 3. `Tracking` : les cues
    /// suivantes ne sont pas protégées.
    CopyCue { from: CueNumber, to: CueNumber, tracking: bool },
    /// `Move Cue 3 At 2.5`.
    MoveCue { from: CueNumber, to: CueNumber, tracking: bool },
    /// `Copy Group 3 At 7`, `Copy Preset 4.1 At 4.5`, `Copy Macro 2 At 9`,
    /// `Copy Executor 3 At 2.5` : la case d'arrivée doit être libre.
    Copy { from: Slot, to: Slot },
    /// `Move Group 3 At 7` : si la case d'arrivée est prise, les deux s'échangent.
    Move { from: Slot, to: Slot },
    /// `Pause` : fige l'executor (fondus, attentes, chenillard, effets), ou le relance.
    Pause(Option<ExecutorRef>),
    /// `Fixture 5 Park` ou `Park Fixture 5` : la sélection reste à sa valeur de sortie.
    Park(Option<Selection>),
    /// `Fixture 5 Unpark` : la libère.
    Unpark(Option<Selection>),
    /// `Unpark All` : libère tout ce qui est parqué.
    UnparkAll,
    /// `Speed 2 At 96` : tempo d'un master de vitesse, en BPM.
    SpeedMaster(usize, f32),
    /// `ProgTime` bascule, `ProgTime Off` l'éteint, `ProgTime 2` l'allume avec un fondu de
    /// 2 s (`ProgTime 2 Delay 1` : et un délai).
    ProgTime { on: Option<bool>, fade: Option<f32>, delay: Option<f32> },
    /// `Fan 3` : forme des éventails (1 Linéaire, 2 Inversé, 3 Depuis le centre, 4 Vers le
    /// centre, 5 Hasard) ; `Fan Off` revient au linéaire.
    Fan(u32),
    /// `Wings 2` : la sélection coupée en 2 ailes, en miroir ; `Wings Off` : une seule.
    Wings(u8),
    /// Les pas du dernier effet lancé dans le programmer.
    Step(StepCommand),
    /// `Store Preset 1.5 Fan` : preset en éventail, celui des valeurs de la sélection.
    StoreFan { family: FeatureGroup, number: u32, name: Option<String> },
    /// `Dmx 1 Thru 12 At 255` : force des canaux DMX par-dessus tout, pour essayer.
    /// `channels` absent : `Dmx Off`, tous les canaux forcés.
    Dmx { channels: Option<Vec<DmxAddress>>, action: DmxAction },
}

/// Un canal DMX : univers à partir de 1, canal de 1 à 512.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DmxAddress {
    pub universe: u32,
    pub channel: u16,
}

impl DmxAddress {
    /// Rang de l'adresse tous univers confondus : une plage peut passer d'un univers au suivant.
    fn linear(self) -> i64 {
        (i64::from(self.universe) - 1) * 512 + i64::from(self.channel) - 1
    }

    fn from_linear(i: i64) -> Self {
        Self { universe: (i / 512 + 1) as u32, channel: (i % 512 + 1) as u16 }
    }
}

impl std::fmt::Display for DmxAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.universe, self.channel)
    }
}

/// Ce que `Dmx` fait des canaux.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DmxAction {
    /// Force les canaux : une valeur, ou un éventail de `from` à `to` (puis `back`).
    Set { from: u8, to: Option<u8>, back: Option<u8> },
    /// Rend les canaux au moteur.
    Release,
}

impl DmxAction {
    /// Valeurs des `count` canaux, dans l'ordre : l'éventail est linéaire, aller puis retour.
    pub fn values(self, count: usize) -> Vec<u8> {
        let Self::Set { from, to, back } = self else { return Vec::new() };
        let lerp = |a: u8, b: u8, t: f32| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
        (0..count)
            .map(|i| {
                let t = if count > 1 { i as f32 / (count - 1) as f32 } else { 0.0 };
                match (to, back) {
                    (None, _) => from,
                    (Some(to), None) => lerp(from, to, t),
                    (Some(to), Some(_)) if t <= 0.5 => lerp(from, to, t * 2.0),
                    (Some(to), Some(back)) => lerp(to, back, t * 2.0 - 1.0),
                }
            })
            .collect()
    }
}

/// `Step …` : agit sur les pas du dernier effet du programmer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StepCommand {
    /// `Step` : un pas de plus, fait des valeurs du programmer.
    Programmer,
    /// `Step Preset 4.1` : un pas de plus, le preset 4.1.
    Preset(FeatureGroup, u32),
    /// `Step Delete 2` : retire le pas 2.
    Delete(u32),
    /// `Step Transition 50` : part de chaque pas passée à glisser, en pourcentage.
    Transition(f32),
    /// `Step Off` : plus aucun pas.
    Off,
}

struct Parser {
    tokens: Vec<Token>,
    position: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.position)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.position).cloned();
        self.position += 1;
        token
    }

    fn eat(&mut self, keyword: Keyword) -> bool {
        if self.peek() == Some(&Token::Keyword(keyword)) {
            self.position += 1;
            true
        } else {
            false
        }
    }

    /// `%` facultatif après une valeur.
    fn eat_percent(&mut self) -> bool {
        let percent = self.peek() == Some(&Token::Percent);
        self.position += usize::from(percent);
        percent
    }

    /// Une adresse DMX : `17` (dans l'univers `universe`) ou `2.17`.
    fn dmx_address(&mut self, universe: u32) -> Result<DmxAddress, SyntaxError> {
        let text = self.number("adresse DMX")?;
        let invalid = || SyntaxError(format!("adresse DMX invalide : {text} (17, ou 2.17 pour l'univers 2)"));
        let (universe, channel) = match text.split_once('.') {
            Some((u, c)) => (u.parse().map_err(|_| invalid())?, c.parse::<u16>().map_err(|_| invalid())?),
            None => (universe, text.parse::<u16>().map_err(|_| invalid())?),
        };
        if universe == 0 {
            return Err(SyntaxError(format!("univers 0 : les univers comptent à partir de 1 ({text})")));
        }
        if !(1..=512).contains(&channel) {
            return Err(SyntaxError(format!("canal hors limites : {channel} (1 à 512)")));
        }
        Ok(DmxAddress { universe, channel })
    }

    /// `1 Thru 12 + 20 - 5`, `2.1 Thru 2.512`, `Universe 2` : les canaux, dans l'ordre tapé,
    /// sans doublon. Un numéro seul reste dans l'univers de l'adresse précédente.
    fn dmx_channels(&mut self) -> Result<Vec<DmxAddress>, SyntaxError> {
        let mut channels: Vec<DmxAddress> = Vec::new();
        let mut universe = 1;
        let mut add = true;
        loop {
            let range: Vec<DmxAddress> = if self.eat(Keyword::Universe) {
                universe = self.integer("numéro d'univers")?;
                if universe == 0 {
                    return Err(SyntaxError("les univers comptent à partir de 1".into()));
                }
                (1..=512).map(|channel| DmxAddress { universe, channel }).collect()
            } else {
                let first = self.dmx_address(universe)?;
                universe = first.universe;
                if self.eat(Keyword::Thru) {
                    let last = self.dmx_address(universe)?;
                    universe = last.universe;
                    let (a, b) = (first.linear(), last.linear());
                    let step: i64 = if b >= a { 1 } else { -1 };
                    std::iter::successors(Some(a), |i| (*i != b).then_some(i + step)).map(DmxAddress::from_linear).collect()
                } else {
                    vec![first]
                }
            };
            if add {
                for address in range {
                    if !channels.contains(&address) {
                        channels.push(address);
                    }
                }
            } else {
                channels.retain(|c| !range.contains(c));
            }
            match self.peek() {
                Some(Token::Plus) => add = true,
                Some(Token::Minus) => add = false,
                Some(Token::Number(_)) => return Err(SyntaxError("utiliser + ou - entre deux adresses".into())),
                _ => break,
            }
            self.position += 1;
        }
        if channels.is_empty() {
            return Err(SyntaxError("aucun canal DMX".into()));
        }
        Ok(channels)
    }

    /// Une valeur DMX : 0 à 255, `Full` (255), ou un pourcentage suivi de `%`.
    fn dmx_value(&mut self) -> Result<u8, SyntaxError> {
        if self.eat(Keyword::Full) {
            return Ok(255);
        }
        let text = self.number("valeur DMX (0 à 255, 50 % ou Full)")?;
        let value: f32 = text.parse().map_err(|_| SyntaxError(format!("valeur invalide : {text}")))?;
        if self.eat_percent() {
            if !(0.0..=100.0).contains(&value) {
                return Err(SyntaxError(format!("pourcentage hors limites : {value} (0 à 100)")));
            }
            return Ok((value * 2.55).round() as u8);
        }
        if !(0.0..=255.0).contains(&value) || value.fract() != 0.0 {
            return Err(SyntaxError(format!("valeur DMX hors limites : {text} (0 à 255, ou 50 % en pourcentage)")));
        }
        Ok(value as u8)
    }

    /// `Dmx 1 Thru 12 At 255`, `Dmx 2.1 Thru 2.12 At 0 Thru 255`, `Dmx 17 Off`, `Dmx Off`.
    fn dmx(&mut self) -> Result<Command, SyntaxError> {
        if self.eat(Keyword::Off) {
            return Ok(Command::Dmx { channels: None, action: DmxAction::Release });
        }
        let channels = Some(self.dmx_channels()?);
        if self.eat(Keyword::Off) {
            return Ok(Command::Dmx { channels, action: DmxAction::Release });
        }
        if !self.eat(Keyword::At) {
            return Err(SyntaxError("Dmx 1 Thru 12 At 255 ou Dmx 1 Thru 12 Off attendu".into()));
        }
        let from = self.dmx_value()?;
        let to = if self.eat(Keyword::Thru) { Some(self.dmx_value()?) } else { None };
        let back = if to.is_some() && self.eat(Keyword::Thru) { Some(self.dmx_value()?) } else { None };
        Ok(Command::Dmx { channels, action: DmxAction::Set { from, to, back } })
    }

    fn number(&mut self, what: &str) -> Result<String, SyntaxError> {
        match self.next() {
            Some(Token::Number(n)) => Ok(n),
            _ => Err(SyntaxError(format!("{what} attendu"))),
        }
    }

    fn integer(&mut self, what: &str) -> Result<u32, SyntaxError> {
        let text = self.number(what)?;
        text.parse().map_err(|_| SyntaxError(format!("{what} invalide : {text}")))
    }

    fn target(&mut self) -> Result<Target, SyntaxError> {
        let text = self.number("numéro de fixture")?;
        text.parse().map_err(SyntaxError)
    }

    fn preset_ref(&mut self) -> Result<(FeatureGroup, u32), SyntaxError> {
        let text = self.number("numéro de preset (ex. 4.1)")?;
        let (family, number) = text
            .split_once('.')
            .and_then(|(f, n)| Some((f.parse().ok()?, n.parse().ok()?)))
            .ok_or_else(|| SyntaxError(format!("preset « {text} » : écrire famille.numéro, ex. 4.1")))?;
        let family = FeatureGroup::from_preset_number(family)
            .ok_or_else(|| SyntaxError(format!("famille de preset inconnue : {family} (1 à 7)")))?;
        Ok((family, number))
    }

    fn cue_number(&mut self) -> Result<CueNumber, SyntaxError> {
        self.number("numéro de cue")?.parse().map_err(SyntaxError)
    }

    fn optional_cue_number(&mut self) -> Result<Option<CueNumber>, SyntaxError> {
        match self.peek() {
            Some(Token::Number(_)) => Ok(Some(self.cue_number()?)),
            _ => Ok(None),
        }
    }

    /// `3` ou `2.3` (page 2, place 3).
    fn executor_ref(&mut self) -> Result<ExecutorRef, SyntaxError> {
        let text = self.number("numéro d'executor")?;
        let invalid = || SyntaxError(format!("executor invalide : {text} (place 1 à {SLOTS_PER_PAGE}, ou page.place)"));
        let (page, slot) = match text.split_once('.') {
            Some((page, slot)) => (Some(page.parse::<u32>().map_err(|_| invalid())?), slot),
            None => (None, text.as_str()),
        };
        let slot: u32 = slot.parse().map_err(|_| invalid())?;
        if !(1..=SLOTS_PER_PAGE).contains(&slot) {
            return Err(invalid());
        }
        if let Some(page) = page.filter(|p| !(1..=MAX_PAGE).contains(p)) {
            return Err(SyntaxError(format!("page invalide : {page} (1 à {MAX_PAGE})")));
        }
        Ok(ExecutorRef { page, slot })
    }

    /// `Executor 2` facultatif après Go, Back, Off.
    fn optional_executor(&mut self) -> Result<Option<ExecutorRef>, SyntaxError> {
        if self.eat(Keyword::Executor) { Ok(Some(self.executor_ref()?)) } else { Ok(None) }
    }

    fn seconds(&mut self) -> Result<f32, SyntaxError> {
        let text = self.number("durée en secondes")?;
        text.parse::<f32>()
            .ok()
            .filter(|s| (0.0..=3600.0).contains(s))
            .ok_or_else(|| SyntaxError(format!("durée invalide : {text} (0 à 3600 s)")))
    }

    /// `Group 3`, `Preset 4.1`, `Macro 2`, `Executor 2.5` ; `None` si aucun de ces mots.
    fn slot_ref(&mut self) -> Option<Result<Slot, SyntaxError>> {
        let slot = if self.eat(Keyword::Group) {
            self.integer("numéro de groupe").map(Slot::Group)
        } else if self.eat(Keyword::Preset) {
            self.preset_ref().map(|(family, number)| Slot::Preset(family, number))
        } else if self.eat(Keyword::Macro) {
            self.integer("numéro de macro").map(Slot::Macro)
        } else if self.eat(Keyword::Executor) {
            self.executor_ref().map(Slot::Executor)
        } else {
            return None;
        };
        Some(slot)
    }

    /// Arrivée d'un Copy ou d'un Move : même sorte que le départ, le mot peut être omis ;
    /// pour un preset, un numéro seul reste dans la famille (`Move Preset 4.1 At 5`).
    fn slot_destination(&mut self, from: Slot) -> Result<Slot, SyntaxError> {
        let to = match from {
            Slot::Group(_) => {
                self.eat(Keyword::Group);
                Slot::Group(self.integer("numéro de groupe")?)
            }
            Slot::Macro(_) => {
                self.eat(Keyword::Macro);
                Slot::Macro(self.integer("numéro de macro")?)
            }
            Slot::Executor(_) => {
                self.eat(Keyword::Executor);
                Slot::Executor(self.executor_ref()?)
            }
            Slot::Preset(family, _) => {
                self.eat(Keyword::Preset);
                match self.peek() {
                    Some(Token::Number(text)) if !text.contains('.') => Slot::Preset(family, self.integer("numéro de preset")?),
                    _ => {
                        let (to_family, number) = self.preset_ref()?;
                        if to_family != family {
                            return Err(SyntaxError(format!(
                                "un preset reste dans sa famille : {} vers {}",
                                family.preset_number(),
                                to_family.preset_number()
                            )));
                        }
                        Slot::Preset(family, number)
                    }
                }
            }
        };
        Ok(to)
    }

    /// `IfOutput`, `IfOutput At 50 Thru 75`, `IfOutput Preset 4.1`, `IfOutput Executor 3`,
    /// `IfOutput Cue 5`, `IfOutput Group 2` ; `IfProg`, `IfProg Preset 4.1`,
    /// `IfProg Attribute "Pan"`, `IfProg Group 2`. `None` : plus de filtre.
    fn filter(&mut self) -> Result<Option<Filter>, SyntaxError> {
        if self.eat(Keyword::IfOutput) {
            let filter = if self.eat(Keyword::At) {
                let from = self.level()?;
                let to = if self.eat(Keyword::Thru) { self.level()? } else { from };
                OutputFilter::Level { from: from.min(to), to: from.max(to) }
            } else if self.eat(Keyword::Preset) {
                let (family, number) = self.preset_ref()?;
                OutputFilter::Preset(family, number)
            } else if self.eat(Keyword::Executor) {
                OutputFilter::Executor(self.executor_ref()?)
            } else if self.eat(Keyword::Cue) {
                OutputFilter::Cue(self.cue_number()?)
            } else if self.eat(Keyword::Group) {
                OutputFilter::Group(self.integer("numéro de groupe")?)
            } else {
                OutputFilter::On
            };
            return Ok(Some(Filter::Output(filter)));
        }
        if self.eat(Keyword::IfProg) {
            let filter = if self.eat(Keyword::Preset) {
                let (family, number) = self.preset_ref()?;
                ProgFilter::Preset(family, number)
            } else if self.eat(Keyword::Attribute) {
                ProgFilter::Attribute(self.text().ok_or_else(|| SyntaxError("nom d'attribut entre guillemets attendu : Attribute \"Pan\"".into()))?)
            } else if self.eat(Keyword::Group) {
                ProgFilter::Group(self.integer("numéro de groupe")?)
            } else {
                ProgFilter::Any
            };
            return Ok(Some(Filter::Prog(filter)));
        }
        Ok(None)
    }

    fn object(&mut self) -> Result<Object, SyntaxError> {
        if self.eat(Keyword::Cue) {
            return Ok(Object::Cue(self.optional_cue_number()?));
        }
        if self.eat(Keyword::Macro) {
            return Ok(Object::Macro(self.integer("numéro de macro")?));
        }
        if self.eat(Keyword::Group) {
            Ok(Object::Group(self.integer("numéro de groupe")?))
        } else if self.eat(Keyword::Preset) {
            let (family, number) = self.preset_ref()?;
            Ok(Object::Preset(family, number))
        } else {
            Err(SyntaxError("Group, Preset, Cue ou Macro attendu".into()))
        }
    }

    fn text(&mut self) -> Option<String> {
        match self.peek() {
            Some(Token::Text(_)) => match self.next() {
                Some(Token::Text(t)) => Some(t),
                _ => None,
            },
            _ => None,
        }
    }

    /// `Fixture 1 Thru 4 + 6 - 2 + Group 3`
    fn selection(&mut self) -> Result<Option<Selection>, SyntaxError> {
        let mut items = Vec::new();
        // Type d'objet en cours : après `+`, un nombre seul garde le même type.
        let mut kind: Option<Keyword> = None;
        let mut add = true;
        loop {
            if let Some(Token::Keyword(k @ (Keyword::Fixture | Keyword::Group))) = self.peek() {
                kind = Some(*k);
                self.position += 1;
            }
            let item = match kind {
                Some(Keyword::Fixture) => {
                    let first = self.target()?;
                    if self.eat(Keyword::Thru) {
                        Item::Range(first, self.target()?)
                    } else {
                        Item::Target(first)
                    }
                }
                Some(Keyword::Group) => Item::Group(self.integer("numéro de groupe")?),
                _ => break,
            };
            items.push((add, item));
            match self.peek() {
                Some(Token::Plus) => add = true,
                Some(Token::Minus) => add = false,
                Some(Token::Number(_)) => {
                    return Err(SyntaxError("utiliser + ou - entre deux numéros".into()));
                }
                _ => break,
            }
            self.position += 1;
        }
        Ok((!items.is_empty()).then_some(Selection { items }))
    }

    fn value(&mut self) -> Result<Value, SyntaxError> {
        // `At + 10` / `At - 10` : relatif à la valeur en cours.
        if let Some(sign) = match self.peek() {
            Some(Token::Plus) => Some(1.0),
            Some(Token::Minus) => Some(-1.0),
            _ => None,
        } {
            self.position += 1;
            let text = self.number("écart (0 à 100)")?;
            let delta: f32 = text.parse().map_err(|_| SyntaxError(format!("écart invalide : {text}")))?;
            if !(0.0..=100.0).contains(&delta) {
                return Err(SyntaxError(format!("écart hors limites : {delta} (0 à 100)")));
            }
            return Ok(Value::Relative(sign * delta));
        }
        let percent = self.level()?;
        // `At 0 Thru 100 [Thru 0]` : éventail sur la sélection.
        if self.eat(Keyword::Thru) {
            let to = self.level()?;
            let back = if self.eat(Keyword::Thru) { Some(self.level()?) } else { None };
            return Ok(Value::Fan { from: percent, to, back });
        }
        Ok(Value::Percent(percent))
    }

    /// `2`, `0 Thru 1`, `0 Thru 1 Thru 0` : des secondes.
    fn time(&mut self) -> Result<Time, SyntaxError> {
        let from = self.seconds()?;
        let to = if self.eat(Keyword::Thru) { Some(self.seconds()?) } else { None };
        let back = if to.is_some() && self.eat(Keyword::Thru) { Some(self.seconds()?) } else { None };
        Ok(Time { from, to, back })
    }

    /// `Fade …` et `Delay …`, dans n'importe quel ordre.
    fn times(&mut self) -> Result<(Option<Time>, Option<Time>), SyntaxError> {
        let (mut fade, mut delay) = (None, None);
        loop {
            if self.eat(Keyword::Fade) {
                fade = Some(self.time()?);
            } else if self.eat(Keyword::Delay) {
                delay = Some(self.time()?);
            } else {
                return Ok((fade, delay));
            }
        }
    }

    /// Un niveau absolu : 0 à 100, ou Full.
    fn level(&mut self) -> Result<f32, SyntaxError> {
        if self.eat(Keyword::Full) {
            return Ok(100.0);
        }
        let text = self.number("valeur (0 à 100 ou Full)")?;
        self.eat_percent();
        let percent: f32 = text.parse().map_err(|_| SyntaxError(format!("valeur invalide : {text}")))?;
        if !(0.0..=100.0).contains(&percent) {
            return Err(SyntaxError(format!("valeur hors limites : {percent} (0 à 100)")));
        }
        Ok(percent)
    }

    fn command(&mut self) -> Result<Command, SyntaxError> {
        let command = match self.peek() {
            Some(Token::Keyword(Keyword::Clear)) => {
                self.position += 1;
                Command::Clear
            }
            Some(Token::Keyword(Keyword::ClearAll)) => {
                self.position += 1;
                Command::ClearAll
            }
            Some(Token::Keyword(Keyword::Blind)) => {
                self.position += 1;
                if self.peek() == Some(&Token::Keyword(Keyword::Off)) {
                    self.position += 1;
                    Command::Blind(Some(false))
                } else {
                    Command::Blind(None)
                }
            }
            Some(Token::Keyword(Keyword::Store)) if self.tokens.get(self.position + 1) == Some(&Token::Keyword(Keyword::Executor)) => {
                self.position += 2;
                Command::StoreExecutor(self.executor_ref()?)
            }
            Some(Token::Keyword(Keyword::Store)) => {
                self.position += 1;
                let object = self.object()?;
                // Nom et temps de fondu facultatifs, dans n'importe quel ordre.
                let (mut name, mut fade, mut fan, mut merge, mut cue_only) = (None, None, false, false, false);
                loop {
                    if self.eat(Keyword::CueOnly) {
                        cue_only = true;
                    } else if self.eat(Keyword::Fan) {
                        fan = true;
                    } else if self.eat(Keyword::Merge) {
                        merge = true;
                    } else if self.eat(Keyword::Fade) {
                        fade = Some(self.seconds()?);
                    } else if let Some(text) = self.text() {
                        name = Some(text);
                    } else {
                        break;
                    }
                }
                if fade.is_some() && !matches!(object, Object::Cue(_)) {
                    return Err(SyntaxError("Fade ne s'applique qu'aux cues".into()));
                }
                if cue_only && !matches!(object, Object::Cue(_)) {
                    return Err(SyntaxError("CueOnly ne s'applique qu'aux cues".into()));
                }
                if merge {
                    if fan || name.is_some() {
                        return Err(SyntaxError("Merge ne se combine ni avec Fan ni avec un nom".into()));
                    }
                    return match object {
                        Object::Group(_) | Object::Preset(..) => Ok(Command::Merge { object, only_existing: false }),
                        _ => Err(SyntaxError("Merge s'applique aux groupes et aux presets (une cue est toujours complétée)".into())),
                    };
                }
                match (fan, object) {
                    (true, Object::Preset(family, number)) => Command::StoreFan { family, number, name },
                    (true, _) => return Err(SyntaxError("Fan ne s'enregistre que dans un preset".into())),
                    (false, object) => Command::Store { object, name, fade, cue_only },
                }
            }
            Some(Token::Keyword(Keyword::Off)) if self.tokens.get(self.position + 1) == Some(&Token::Keyword(Keyword::All)) => {
                self.position += 2;
                Command::OffAll
            }
            Some(Token::Keyword(k @ (Keyword::Go | Keyword::Back | Keyword::Off))) => {
                let k = *k;
                self.position += 1;
                let executor = self.optional_executor()?;
                match k {
                    Keyword::Go => Command::Go(executor),
                    Keyword::Back => Command::Back(executor),
                    _ => Command::Off(executor),
                }
            }
            Some(Token::Keyword(Keyword::Assert)) => {
                self.position += 1;
                Command::Assert(self.optional_executor()?)
            }
            Some(Token::Keyword(Keyword::Pause)) => {
                self.position += 1;
                Command::Pause(self.optional_executor()?)
            }
            Some(Token::Keyword(Keyword::Speed)) => {
                self.position += 1;
                let master = self.integer("numéro de master de vitesse")?;
                if !(1..=SPEED_MASTERS as u32).contains(&master) {
                    return Err(SyntaxError(format!("master de vitesse invalide : {master} (1 à {SPEED_MASTERS})")));
                }
                if !self.eat(Keyword::At) {
                    return Err(SyntaxError(format!("Speed {master} At <BPM> attendu")));
                }
                let text = self.number("tempo en BPM")?;
                let bpm = text
                    .parse::<f32>()
                    .ok()
                    .filter(|b| (1.0..=999.0).contains(b))
                    .ok_or_else(|| SyntaxError(format!("tempo invalide : {text} (1 à 999 BPM)")))?;
                Command::SpeedMaster(master as usize, bpm)
            }
            Some(Token::Keyword(Keyword::Effect)) => {
                self.position += 1;
                Command::ApplyEffect(self.integer("numéro d'effet")?)
            }
            Some(Token::Keyword(Keyword::Step)) => {
                self.position += 1;
                let step = if self.eat(Keyword::Preset) {
                    let (family, number) = self.preset_ref()?;
                    StepCommand::Preset(family, number)
                } else if self.eat(Keyword::Delete) {
                    StepCommand::Delete(self.integer("numéro du pas")?)
                } else if self.eat(Keyword::Transition) {
                    StepCommand::Transition(self.level()?)
                } else if self.eat(Keyword::Off) {
                    StepCommand::Off
                } else {
                    StepCommand::Programmer
                };
                Command::Step(step)
            }
            Some(Token::Keyword(Keyword::Fan)) => {
                self.position += 1;
                if self.eat(Keyword::Off) {
                    Command::Fan(1)
                } else {
                    let number = self.integer("forme d'éventail (1 à 5)")?;
                    if crate::spreading::Shape::from_number(number).is_none() {
                        return Err(SyntaxError(format!("forme d'éventail invalide : {number} (1 à 5)")));
                    }
                    Command::Fan(number)
                }
            }
            Some(Token::Keyword(Keyword::Wings)) => {
                self.position += 1;
                if self.eat(Keyword::Off) {
                    Command::Wings(1)
                } else {
                    let max = crate::spreading::MAX_WINGS;
                    let wings = self.integer("nombre d'ailes")?;
                    if !(1..=max as u32).contains(&wings) {
                        return Err(SyntaxError(format!("nombre d'ailes invalide : {wings} (1 à {max})")));
                    }
                    Command::Wings(wings as u8)
                }
            }
            Some(Token::Keyword(Keyword::ProgTime)) => {
                self.position += 1;
                if self.eat(Keyword::Off) {
                    Command::ProgTime { on: Some(false), fade: None, delay: None }
                } else {
                    let fade = match self.peek() {
                        Some(Token::Number(_)) => Some(self.seconds()?),
                        _ => None,
                    };
                    let delay = if self.eat(Keyword::Delay) { Some(self.seconds()?) } else { None };
                    let on = (fade.is_some() || delay.is_some()).then_some(true);
                    Command::ProgTime { on, fade, delay }
                }
            }
            Some(Token::Keyword(Keyword::Tempo)) => {
                self.position += 1;
                let text = self.number("tempo en BPM")?;
                let bpm = text
                    .parse::<f32>()
                    .ok()
                    .filter(|b| (1.0..=999.0).contains(b))
                    .ok_or_else(|| SyntaxError(format!("tempo invalide : {text} (1 à 999 BPM)")))?;
                Command::SetTempo(bpm)
            }
            Some(Token::Keyword(Keyword::Goto)) => {
                self.position += 1;
                if !self.eat(Keyword::Cue) {
                    return Err(SyntaxError("Goto Cue <numéro> attendu".into()));
                }
                Command::Goto(self.cue_number()?)
            }
            Some(Token::Keyword(Keyword::Page)) => {
                self.position += 1;
                match self.next() {
                    Some(Token::Plus) => Command::Page(PageMove::Next),
                    Some(Token::Minus) => Command::Page(PageMove::Previous),
                    Some(Token::Number(n)) => match n.parse::<u32>() {
                        Ok(page) if (1..=MAX_PAGE).contains(&page) => Command::Page(PageMove::To(page)),
                        _ => return Err(SyntaxError(format!("page invalide : {n} (1 à {MAX_PAGE})"))),
                    },
                    _ => return Err(SyntaxError("Page <numéro>, Page + ou Page - attendu".into())),
                }
            }
            Some(Token::Keyword(Keyword::Macro)) => {
                self.position += 1;
                Command::Macro(self.integer("numéro de macro")?)
            }
            Some(Token::Keyword(keyword @ (Keyword::Sound | Keyword::Video))) => {
                let keyword = *keyword;
                let video = keyword == Keyword::Video;
                self.position += 1;
                let number = match self.peek() {
                    Some(Token::Number(_)) => Some(self.integer(if video { "numéro de clip" } else { "numéro de son" })?),
                    _ => None,
                };
                let stop = if self.eat(Keyword::Off) {
                    Some(if self.eat(Keyword::Fade) { self.seconds()? } else { 0.0 })
                } else {
                    None
                };
                if number.is_none() && stop.is_none() {
                    let word = keyword.name();
                    return Err(SyntaxError(format!("{word} <numéro>, {word} <numéro> Off ou {word} Off attendu")));
                }
                if video { Command::Video { number, stop } } else { Command::Sound { number, stop } }
            }
            Some(Token::Keyword(Keyword::Wait)) => {
                self.position += 1;
                Command::Wait(self.seconds()?)
            }
            Some(Token::Keyword(Keyword::Osc)) => {
                self.position += 1;
                let usage = || SyntaxError("Osc \"destination\" \"/adresse\" [valeurs] attendu".into());
                let destination = self.text().ok_or_else(usage)?;
                let address = self.text().filter(|a| a.starts_with('/')).ok_or_else(usage)?;
                let mut args = Vec::new();
                while let Some(token) = self.next() {
                    let (sign, token) = match token {
                        Token::Minus => (-1.0, self.next().ok_or_else(|| SyntaxError("nombre attendu après -".into()))?),
                        other => (1.0, other),
                    };
                    args.push(match token {
                        Token::Number(n) if !n.contains('.') => {
                            OscArg::Int(n.parse::<i32>().map_err(|_| SyntaxError(format!("nombre trop grand : {n}")))? * sign as i32)
                        }
                        Token::Number(n) => OscArg::Float(n.parse::<f32>().map_err(|_| SyntaxError(format!("nombre invalide : {n}")))? * sign),
                        Token::Text(t) if sign > 0.0 => OscArg::Text(t),
                        other => return Err(SyntaxError(format!("valeur OSC inattendue : {other:?}"))),
                    });
                }
                Command::Osc { destination, address, args }
            }
            Some(Token::Keyword(k @ (Keyword::Block | Keyword::Unblock))) => {
                let k = *k;
                self.position += 1;
                if !self.eat(Keyword::Cue) {
                    return Err(SyntaxError(format!("{} Cue <numéro> attendu", k.name())));
                }
                let number = self.cue_number()?;
                if k == Keyword::Block { Command::Block(number) } else { Command::Unblock(number) }
            }
            Some(Token::Keyword(Keyword::Cue)) => {
                self.position += 1;
                let number = self.cue_number()?;
                let trigger = if self.eat(Keyword::Follow) {
                    CueTrigger::Follow
                } else if self.eat(Keyword::Wait) {
                    CueTrigger::Wait(self.seconds()?)
                } else if self.eat(Keyword::Go) {
                    CueTrigger::Go
                } else {
                    return Err(SyntaxError(format!("Cue {number} Follow, Cue {number} Wait <secondes> ou Cue {number} Go attendu")));
                };
                Command::Trigger(number, trigger)
            }
            Some(Token::Keyword(Keyword::Highlight)) => {
                self.position += 1;
                Command::Highlight(if self.eat(Keyword::Off) { Some(false) } else { None })
            }
            Some(Token::Keyword(Keyword::Next)) => {
                self.position += 1;
                Command::Next
            }
            Some(Token::Keyword(Keyword::Previous)) => {
                self.position += 1;
                Command::Previous
            }
            Some(Token::Keyword(Keyword::All)) => {
                self.position += 1;
                Command::All
            }
            Some(Token::Keyword(k @ (Keyword::Copy | Keyword::Move))) => {
                let k = *k;
                self.position += 1;
                let usage = || SyntaxError(format!("{} Cue, Group, Preset, Macro ou Executor <numéro> At <numéro> attendu", k.name()));
                if !self.eat(Keyword::Cue) {
                    let from = self.slot_ref().ok_or_else(usage)??;
                    if !self.eat(Keyword::At) {
                        return Err(usage());
                    }
                    let to = self.slot_destination(from)?;
                    return Ok(if k == Keyword::Copy { Command::Copy { from, to } } else { Command::Move { from, to } });
                }
                let from = self.cue_number()?;
                if !self.eat(Keyword::At) {
                    return Err(usage());
                }
                self.eat(Keyword::Cue);
                let to = self.cue_number()?;
                let tracking = self.eat(Keyword::Tracking);
                if k == Keyword::Copy { Command::CopyCue { from, to, tracking } } else { Command::MoveCue { from, to, tracking } }
            }
            Some(Token::Keyword(Keyword::Oops)) => {
                self.position += 1;
                Command::Oops
            }
            Some(Token::Keyword(Keyword::Dmx)) => {
                self.position += 1;
                self.dmx()?
            }
            Some(Token::Keyword(Keyword::GrandMaster)) => {
                self.position += 1;
                if !self.eat(Keyword::At) {
                    return Err(SyntaxError("GrandMaster At <0 à 100> attendu".into()));
                }
                Command::GrandMaster(self.value()?)
            }
            Some(Token::Keyword(Keyword::Update))
                if matches!(self.tokens.get(self.position + 1), Some(Token::Keyword(Keyword::Preset | Keyword::Group))) =>
            {
                self.position += 1;
                let object = self.object()?;
                let merge = self.eat(Keyword::Merge);
                Command::Merge { object, only_existing: matches!(object, Object::Preset(..)) && !merge }
            }
            Some(Token::Keyword(Keyword::Update)) => {
                self.position += 1;
                let executor = self.optional_executor()?;
                let cue = if self.eat(Keyword::Cue) { Some(self.cue_number()?) } else { None };
                let cue_only = self.eat(Keyword::CueOnly);
                Command::Update { executor, cue, cue_only }
            }
            Some(Token::Keyword(Keyword::Fix)) => {
                self.position += 1;
                self.eat(Keyword::Executor);
                Command::Fix(self.executor_ref()?)
            }
            Some(Token::Keyword(Keyword::Executor)) => {
                self.position += 1;
                let executor = self.executor_ref()?;
                if self.eat(Keyword::Fader) {
                    let fader = self.integer("numéro de fader")?;
                    if !self.eat(Keyword::At) {
                        return Err(SyntaxError("Executor 3 Fader 2 At 50 attendu".into()));
                    }
                    let Value::Percent(p) = self.value()? else {
                        return Err(SyntaxError("niveau de fader absolu attendu : Executor 3 Fader 2 At 50".into()));
                    };
                    match fader {
                        1 => Command::SetFader(executor, p),
                        n => Command::SetExecutorFader(executor, n, p),
                    }
                } else if self.eat(Keyword::At) {
                    let Value::Percent(p) = self.value()? else {
                        return Err(SyntaxError("niveau de fader absolu attendu : Executor 3 At 50".into()));
                    };
                    Command::SetFader(executor, p)
                } else {
                    Command::SelectExecutor(executor)
                }
            }
            Some(Token::Keyword(Keyword::Label)) => {
                self.position += 1;
                let object = self.object()?;
                if object == Object::Cue(None) {
                    return Err(SyntaxError("numéro de cue attendu".into()));
                }
                let name = self.text().ok_or_else(|| SyntaxError("nom entre guillemets attendu".into()))?;
                Command::Label { object, name }
            }
            Some(Token::Keyword(Keyword::Delete)) => {
                self.position += 1;
                let object = self.object()?;
                if object == Object::Cue(None) {
                    return Err(SyntaxError("numéro de cue attendu".into()));
                }
                Command::Delete(object)
            }
            Some(Token::Keyword(Keyword::Preset)) => {
                self.position += 1;
                let (family, number) = self.preset_ref()?;
                Command::ApplyPreset(family, number)
            }
            _ => {
                let selection = self.selection()?;
                if matches!(self.peek(), Some(Token::Keyword(Keyword::IfOutput | Keyword::IfProg))) {
                    let mut filters = Vec::new();
                    while let Some(filter) = self.filter()? {
                        filters.push(filter);
                    }
                    return self.end(Command::Filter { selection, filters });
                }
                if self.eat(Keyword::Release) {
                    return self.end(Command::Release(selection));
                }
                // `Fixture 5 Park` ou `Park Fixture 5`.
                if self.eat(Keyword::Park) {
                    let selection = match selection {
                        Some(selection) => Some(selection),
                        None => self.selection()?,
                    };
                    return self.end(Command::Park(selection));
                }
                if self.eat(Keyword::Unpark) {
                    if selection.is_none() && self.eat(Keyword::All) {
                        return self.end(Command::UnparkAll);
                    }
                    let selection = match selection {
                        Some(selection) => Some(selection),
                        None => self.selection()?,
                    };
                    return self.end(Command::Unpark(selection));
                }
                let attribute = if self.eat(Keyword::Attribute) {
                    let name = self.text().ok_or_else(|| SyntaxError("nom d'attribut entre guillemets attendu : Attribute \"Pan\"".into()))?;
                    if !matches!(self.peek(), Some(Token::Keyword(Keyword::At))) {
                        return Err(SyntaxError(format!("At attendu après Attribute \"{name}\"")));
                    }
                    Some(name)
                } else {
                    None
                };
                if attribute.is_none()
                    && self.peek() == Some(&Token::Keyword(Keyword::At))
                    && matches!(self.tokens.get(self.position + 1), Some(Token::Keyword(Keyword::Cue | Keyword::Executor)))
                {
                    self.position += 1;
                    let executor = self.optional_executor()?;
                    if !self.eat(Keyword::Cue) {
                        return Err(SyntaxError("At Executor 3 Cue <numéro> attendu".into()));
                    }
                    let cue = self.cue_number()?;
                    let tracking = self.eat(Keyword::Tracking);
                    return self.end(Command::LoadCue { selection, executor, cue, tracking });
                }
                // `At Preset 4.1` et `At Fixture 7` : valeurs prises ailleurs.
                if self.peek() == Some(&Token::Keyword(Keyword::At))
                    && matches!(self.tokens.get(self.position + 1), Some(Token::Keyword(Keyword::Preset | Keyword::Fixture)))
                {
                    self.position += 1;
                    if self.eat(Keyword::Preset) {
                        if attribute.is_some() {
                            return Err(SyntaxError("At Preset : le preset dit déjà quels attributs il donne".into()));
                        }
                        let (family, number) = self.preset_ref()?;
                        let (fade, delay) = self.times()?;
                        return self.end(Command::AtPreset { selection, family, number, fade, delay });
                    }
                    self.eat(Keyword::Fixture);
                    let source = self.target()?;
                    let (fade, delay) = self.times()?;
                    return self.end(Command::AtFixture { selection, attribute, source, fade, delay });
                }
                let value = if self.eat(Keyword::At) { Some(self.value()?) } else { None };
                let (fade, delay) = self.times()?;
                if selection.is_none() && value.is_none() && fade.is_none() && delay.is_none() {
                    return Err(SyntaxError(match self.peek() {
                        Some(Token::Number(_)) => "un numéro seul ne suffit pas : Fixture 1, Group 2…".into(),
                        Some(other) => format!("commande inattendue : {other:?}"),
                        None => "commande vide".into(),
                    }));
                }
                Command::Select { selection, attribute, value, fade, delay }
            }
        };
        self.end(command)
    }

    /// La commande doit s'arrêter là.
    fn end(&self, command: Command) -> Result<Command, SyntaxError> {
        if let Some(token) = self.peek() {
            return Err(SyntaxError(format!("en trop en fin de commande : {token:?}")));
        }
        Ok(command)
    }
}

pub fn parse(line: &str) -> Result<Command, SyntaxError> {
    let tokens = tokenize(line)?;
    if tokens.is_empty() {
        return Err(SyntaxError("commande vide".into()));
    }
    Parser { tokens, position: 0 }.command()
}

/// Raccourci pour les tests et l'aide : `Target` d'une fixture entière.
pub fn fixture(id: u32) -> Target {
    Target::whole(FixtureId(id))
}

/// Référence des commandes, aussi affichée par l'aide de Folie.
pub const REFERENCE: &str = include_str!("../../../docs/commandes.md");

#[cfg(test)]
mod tests {
    use super::*;

    /// La référence suit le langage : chaque mot-clé y figure, et chaque exemple de ses
    /// tableaux « Commande » est une commande valide.
    #[test]
    fn reference_covers_the_language() {
        for (_, keyword) in KEYWORDS {
            let name = keyword.name();
            // Le mot entier (pas « Fix » dans « Fixture »).
            let whole = REFERENCE.match_indices(name).any(|(i, _)| {
                let before = REFERENCE[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
                let after = REFERENCE[i + name.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric());
                before && after
            });
            assert!(whole, "{name} absent de docs/commandes.md");
        }
        let mut examples = 0;
        let mut in_commands = false;
        for line in REFERENCE.lines() {
            if line.starts_with("| Commande |") {
                in_commands = true;
                continue;
            }
            if !line.starts_with('|') {
                in_commands = false;
                continue;
            }
            if !in_commands || line.starts_with("|---") {
                continue;
            }
            let first = line.split('|').nth(1).unwrap_or_default();
            for example in first.split('`').skip(1).step_by(2) {
                parse(example).unwrap_or_else(|e| panic!("exemple invalide dans docs/commandes.md : {example} ({e})"));
                examples += 1;
            }
        }
        assert!(examples > 50, "{examples} exemples seulement");
    }

    #[test]
    fn grand_master() {
        assert_eq!(parse("GrandMaster At 80").unwrap(), Command::GrandMaster(Value::Percent(80.0)));
        assert_eq!(parse("grandm at full").unwrap(), Command::GrandMaster(Value::Percent(100.0)));
        assert_eq!(parse("gm at 50").unwrap(), Command::GrandMaster(Value::Percent(50.0)));
        assert!(matches!(parse("gr 2").unwrap(), Command::Select { .. }), "gr reste Group");
        assert!(matches!(parse("de cue 3").unwrap(), Command::Delete(_)), "de reste Delete");
        assert!(matches!(parse("del cue 3").unwrap(), Command::Delete(_)), "del aussi");
        assert_eq!(parse("GrandMaster At - 10").unwrap(), Command::GrandMaster(Value::Relative(-10.0)));
        assert!(parse("GrandMaster 80").is_err());
        assert!(parse("GrandMaster At 120").is_err());
    }

    #[test]
    fn cue_triggers() {
        assert_eq!(parse("Cue 3 Follow").unwrap(), Command::Trigger(CueNumber::whole(3), CueTrigger::Follow));
        assert_eq!(parse("cue 2.5 wait 1,5").unwrap(), Command::Trigger("2.5".parse().unwrap(), CueTrigger::Wait(1.5)));
        assert_eq!(parse("Cue 3 Go").unwrap(), Command::Trigger(CueNumber::whole(3), CueTrigger::Go));
        assert_eq!(parse("cue 3 fo").unwrap(), Command::Trigger(CueNumber::whole(3), CueTrigger::Follow));
        assert!(parse("Cue 3").is_err());
        assert!(parse("Cue 3 Wait").is_err());
        assert!(parse("Wait 2").is_ok(), "Wait seul reste celui des macros");
    }

    fn select(line: &str) -> (Vec<(bool, Item)>, Option<Value>) {
        match parse(line).unwrap() {
            Command::Select { selection, value, .. } => (selection.map(|s| s.items).unwrap_or_default(), value),
            other => panic!("{line} : {other:?}"),
        }
    }

    #[test]
    fn selections_and_values() {
        let (items, value) = select("Fixture 1 Thru 4 At 50");
        assert_eq!(items, [(true, Item::Range(fixture(1), fixture(4)))]);
        assert_eq!(value, Some(Value::Percent(50.0)));

        let (items, _) = select("fi 1 + 3 - 2 + group 5");
        assert_eq!(
            items,
            [
                (true, Item::Target(fixture(1))),
                (true, Item::Target(fixture(3))),
                (false, Item::Target(fixture(2))),
                (true, Item::Group(5)),
            ]
        );

        let (items, _) = select("Fixture 10.1 Thru 10.4");
        let sub = |h| Target { fixture: FixtureId(10), head: Some(h) };
        assert_eq!(items, [(true, Item::Range(sub(0), sub(3)))]);

        assert_eq!(select("G 2 AT FULL").1, Some(Value::Percent(100.0)));
        assert_eq!(select("at 12,5").1, Some(Value::Percent(12.5)));
    }

    #[test]
    fn objects() {
        assert_eq!(parse("Preset 4.1"), Ok(Command::ApplyPreset(FeatureGroup::Color, 1)));
        assert_eq!(
            parse(r#"st g 3 "Cour""#),
            Ok(Command::Store { object: Object::Group(3), name: Some("Cour".into()), fade: None, cue_only: false })
        );
        assert_eq!(
            parse(r#"Label Preset 2.5 "Face""#),
            Ok(Command::Label { object: Object::Preset(FeatureGroup::Position, 5), name: "Face".into() })
        );
        assert_eq!(parse("del p 4.1"), Ok(Command::Delete(Object::Preset(FeatureGroup::Color, 1))));
        assert_eq!(parse("clear"), Ok(Command::Clear));
        assert_eq!(parse("ClearAll"), Ok(Command::ClearAll));
    }

    #[test]
    fn playback_commands() {
        let cue = |s: &str| s.parse::<CueNumber>().unwrap();
        let here = |slot| ExecutorRef { page: None, slot };
        assert_eq!(parse("go"), Ok(Command::Go(None)));
        assert_eq!(parse("Go Executor 3"), Ok(Command::Go(Some(here(3)))));
        assert_eq!(parse("b exec 2"), Ok(Command::Back(Some(here(2)))));
        assert_eq!(parse("Off"), Ok(Command::Off(None)));
        assert_eq!(parse("Goto Cue 2.5"), Ok(Command::Goto(cue("2.5"))));
        assert_eq!(parse("Executor 4"), Ok(Command::SelectExecutor(here(4))));
        assert_eq!(parse("Exec 4 At 75"), Ok(Command::SetFader(here(4), 75.0)));
        assert_eq!(parse("Exec 4 Fader 2 At 30"), Ok(Command::SetExecutorFader(here(4), 2, 30.0)));
        assert_eq!(parse("Exec 4 Fader 1 At 30"), Ok(Command::SetFader(here(4), 30.0)));
        assert!(parse("Exec 4 Fader 2").is_err());
        assert_eq!(
            parse(r#"Store Cue 3 Fade 4 "Entrée""#),
            Ok(Command::Store { object: Object::Cue(Some(cue("3"))), name: Some("Entrée".into()), fade: Some(4.0), cue_only: false })
        );
        assert_eq!(parse("st cu"), Ok(Command::Store { object: Object::Cue(None), name: None, fade: None, cue_only: false }));
        assert_eq!(parse("Delete Cue 1.5"), Ok(Command::Delete(Object::Cue(Some(cue("1.5"))))));
        assert!(parse("Delete Cue").is_err());
        assert!(parse("Store Group 1 Fade 3").is_err());
        assert!(parse("Goto 5").unwrap_err().0.contains("Goto Cue"));
        assert_eq!(parse("eff 3"), Ok(Command::ApplyEffect(3)));
        assert_eq!(parse("Store Exec 4"), Ok(Command::StoreExecutor(here(4))));
        assert_eq!(
            parse("At Cue 5"),
            Ok(Command::LoadCue { selection: None, executor: None, cue: cue("5"), tracking: false })
        );
        assert_eq!(
            parse("at exec 2.3 cue 1.5 tr"),
            Ok(Command::LoadCue {
                selection: None,
                executor: Some(ExecutorRef { page: Some(2), slot: 3 }),
                cue: cue("1.5"),
                tracking: true
            })
        );
        assert!(matches!(parse("Fixture 1 Thru 3 At Cue 2"), Ok(Command::LoadCue { selection: Some(_), .. })));
        assert!(parse("At Executor 3").is_err());
        assert!(parse("At Cue 2 Fade 3").is_err());
        assert_eq!(parse("Update"), Ok(Command::Update { executor: None, cue: None, cue_only: false }));
        let preset = Object::Preset(FeatureGroup::Color, 1);
        assert_eq!(parse("Update Preset 4.1"), Ok(Command::Merge { object: preset, only_existing: true }));
        assert_eq!(parse("Update Preset 4.1 Merge"), Ok(Command::Merge { object: preset, only_existing: false }));
        assert_eq!(parse("Store Preset 4.1 Merge"), Ok(Command::Merge { object: preset, only_existing: false }));
        assert_eq!(parse("Store Group 3 Merge"), Ok(Command::Merge { object: Object::Group(3), only_existing: false }));
        assert_eq!(parse("Update Group 3"), Ok(Command::Merge { object: Object::Group(3), only_existing: false }));
        assert!(parse("Store Cue 3 Merge").is_err());
        assert_eq!(
            parse("Store Cue 3 CueOnly"),
            Ok(Command::Store { object: Object::Cue(Some(cue("3"))), name: None, fade: None, cue_only: true })
        );
        assert_eq!(parse("Update Cue 5 CueOnly"), Ok(Command::Update { executor: None, cue: Some(cue("5")), cue_only: true }));
        assert!(parse("Store Group 3 CueOnly").is_err());
        assert_eq!(parse("IfOutput"), Ok(Command::Filter { selection: None, filters: vec![Filter::Output(OutputFilter::On)] }));
        assert_eq!(
            parse("ifo at 50 thru 75 ifp attribute \"Pan\""),
            Ok(Command::Filter {
                selection: None,
                filters: vec![
                    Filter::Output(OutputFilter::Level { from: 50.0, to: 75.0 }),
                    Filter::Prog(ProgFilter::Attribute("Pan".into()))
                ]
            })
        );
        assert!(matches!(parse("Group 3 IfOutput Preset 4.1"), Ok(Command::Filter { selection: Some(_), .. })));
        assert!(matches!(parse("IfOutput Executor 2.3"), Ok(Command::Filter { selection: None, .. })));
        assert!(matches!(
            parse("Fixture 1 Thru 4 At Preset 4.1 Fade 3"),
            Ok(Command::AtPreset { selection: Some(_), family: FeatureGroup::Color, number: 1, fade: Some(_), delay: None })
        ));
        assert!(matches!(parse("At Fixture 7"), Ok(Command::AtFixture { selection: None, attribute: None, .. })));
        assert!(matches!(parse("Fixture 2 Attribute \"Pan\" At Fixture 7"), Ok(Command::AtFixture { attribute: Some(_), .. })));
        assert_eq!(parse("up cue 5"), Ok(Command::Update { executor: None, cue: Some(cue("5")), cue_only: false }));
        assert_eq!(parse("Update Executor 4 Cue 2"), Ok(Command::Update { executor: Some(here(4)), cue: Some(cue("2")), cue_only: false }));
        assert_eq!(parse("off all"), Ok(Command::OffAll));
        assert_eq!(parse("Tempo 128"), Ok(Command::SetTempo(128.0)));
        assert_eq!(parse("Speed 2 At 96.5"), Ok(Command::SpeedMaster(2, 96.5)));
        assert!(parse("Speed 5 At 96").is_err());
        assert!(parse("Speed 2 96").is_err());
        assert_eq!(parse("Pause"), Ok(Command::Pause(None)));
        assert_eq!(parse("pau exec 3"), Ok(Command::Pause(Some(ExecutorRef { page: None, slot: 3 }))));
        let five = || Some(Selection { items: vec![(true, Item::Target(fixture(5)))] });
        assert_eq!(parse("Fixture 5 Park"), Ok(Command::Park(five())));
        assert_eq!(parse("Park Fixture 5"), Ok(Command::Park(five())));
        assert_eq!(parse("Park"), Ok(Command::Park(None)));
        assert_eq!(parse("Fixture 5 Unpark"), Ok(Command::Unpark(five())));
        assert_eq!(parse("Unpark All"), Ok(Command::UnparkAll));
        assert!(parse("Park 3").is_err());
        // Temps du programmer, et Prog Time.
        let time = |from, to: Option<f32>| Some(Time { from, to, back: None });
        assert_eq!(
            parse("Fixture 5 At 100 Delay 0 Thru 1 Fade 2"),
            Ok(Command::Select { selection: five(), attribute: None, value: Some(Value::Percent(100.0)), fade: time(2.0, None), delay: time(0.0, Some(1.0)) })
        );
        assert_eq!(
            parse("Fixture 5 Delay 0 Thru 1"),
            Ok(Command::Select { selection: five(), attribute: None, value: None, fade: None, delay: time(0.0, Some(1.0)) })
        );
        assert!(matches!(parse("Fade 1,5"), Ok(Command::Select { selection: None, fade: Some(Time { from: 1.5, .. }), .. })));
        assert!(matches!(parse("Delay 0 Thru 1 Thru 0"), Ok(Command::Select { delay: Some(Time { back: Some(0.0), .. }), .. })));
        assert!(parse("Fixture 5 Delay").is_err());
        assert_eq!(parse("ProgTime"), Ok(Command::ProgTime { on: None, fade: None, delay: None }));
        assert_eq!(parse("ProgTime Off"), Ok(Command::ProgTime { on: Some(false), fade: None, delay: None }));
        assert_eq!(parse("prog 2 delay 1"), Ok(Command::ProgTime { on: Some(true), fade: Some(2.0), delay: Some(1.0) }));
        assert_eq!(parse("Fan 3"), Ok(Command::Fan(3)));
        assert_eq!(parse("Step"), Ok(Command::Step(StepCommand::Programmer)));
        assert_eq!(
            parse(r#"Store Preset 1.5 Fan "Vague""#),
            Ok(Command::StoreFan { family: FeatureGroup::Dimmer, number: 5, name: Some("Vague".into()) })
        );
        assert!(parse("Store Cue 3 Fan").is_err());
        assert_eq!(parse("Step Preset 4.1"), Ok(Command::Step(StepCommand::Preset(FeatureGroup::Color, 1))));
        assert_eq!(parse("ste del 2"), Ok(Command::Step(StepCommand::Delete(2))));
        assert_eq!(parse("Step Transition 50"), Ok(Command::Step(StepCommand::Transition(50.0))));
        assert_eq!(parse("Step Off"), Ok(Command::Step(StepCommand::Off)));
        assert!(parse("Step Transition 150").is_err());
        assert!(matches!(parse("st cu"), Ok(Command::Store { .. })), "st reste Store");
        assert_eq!(parse("Fan Off"), Ok(Command::Fan(1)));
        assert!(parse("Fan 6").is_err());
        assert_eq!(parse("Wings 2"), Ok(Command::Wings(2)));
        assert_eq!(parse("wi off"), Ok(Command::Wings(1)));
        assert!(parse("Wings 9").is_err());
        assert!(matches!(parse("fa 2"), Ok(Command::Select { fade: Some(_), .. })), "fa reste Fade");
        assert_eq!(parse("w 2"), Ok(Command::Wait(2.0)), "w reste Wait");
        assert!(parse("Tempo 0").is_err());
        assert!(parse("e 1").unwrap_err().0.contains("ambigu"), "Effect ou Executor");
    }

    #[test]
    fn executor_pages() {
        let on = |page, slot| ExecutorRef { page: Some(page), slot };
        assert_eq!(parse("Page 2"), Ok(Command::Page(PageMove::To(2))));
        assert_eq!(parse("page +"), Ok(Command::Page(PageMove::Next)));
        assert_eq!(parse("pa -"), Ok(Command::Page(PageMove::Previous)));
        assert!(parse("Page 0").is_err());
        assert!(parse("Page").is_err());
        assert_eq!(parse("Go Executor 2.5"), Ok(Command::Go(Some(on(2, 5)))));
        assert_eq!(parse("Exec 3.12 At 80"), Ok(Command::SetFader(on(3, 12), 80.0)));
        assert_eq!(parse("Fix Executor 3"), Ok(Command::Fix(ExecutorRef { page: None, slot: 3 })));
        assert_eq!(parse("fix 2.1"), Ok(Command::Fix(on(2, 1))));
        assert!(parse("Executor 21").is_err(), "20 places par page");
        assert!(parse("Executor 2.0").is_err());
        // Les abréviations courantes ne changent pas.
        assert!(matches!(parse("fi 1 at 50"), Ok(Command::Select { .. })));
        assert_eq!(parse("p 4.1"), Ok(Command::ApplyPreset(FeatureGroup::Color, 1)));
    }

    #[test]
    fn attributes_and_relative_values() {
        let attribute = |line: &str| match parse(line) {
            Ok(Command::Select { attribute, value, .. }) => (attribute, value),
            other => panic!("{line} : {other:?}"),
        };
        assert_eq!(attribute(r#"Attribute "Pan" At 50"#), (Some("Pan".into()), Some(Value::Percent(50.0))));
        assert_eq!(attribute(r#"Fixture 1 Thru 4 att "tilt" at - 5"#), (Some("tilt".into()), Some(Value::Relative(-5.0))));
        assert_eq!(attribute("At + 10"), (None, Some(Value::Relative(10.0))));
        // Éventail : `At 0 Thru 100`, aller-retour `At 0 Thru Full Thru 0`.
        assert_eq!(attribute("At 0 Thru 100"), (None, Some(Value::Fan { from: 0.0, to: 100.0, back: None })));
        assert_eq!(
            attribute(r#"Fixture 1 Thru 5 Attribute "Pan" At 0 Thru Full Thru 0"#),
            (Some("Pan".into()), Some(Value::Fan { from: 0.0, to: 100.0, back: Some(0.0) }))
        );
        assert!(parse("At 0 Thru 120").is_err());
        let fan = Value::Fan { from: 0.0, to: 100.0, back: Some(0.0) };
        let levels: Vec<f32> = (0..5).map(|i| fan.spread(i, 5).unwrap()).collect();
        assert_eq!(levels, [0.0, 50.0, 100.0, 50.0, 0.0]);
        assert_eq!(Value::Fan { from: 20.0, to: 80.0, back: None }.spread(0, 1), Some(20.0), "une seule cible : le départ");
        assert!(parse("At + 120").is_err());
        assert!(parse(r#"Attribute "Pan""#).unwrap_err().0.contains("At attendu"));
        assert!(parse("Attribute At 50").unwrap_err().0.contains("guillemets"));
    }

    #[test]
    fn macros() {
        assert_eq!(parse("Macro 2"), Ok(Command::Macro(2)));
        assert_eq!(parse("Sound 3"), Ok(Command::Sound { number: Some(3), stop: None }));
        assert_eq!(parse("so 3 off fade 2.5"), Ok(Command::Sound { number: Some(3), stop: Some(2.5) }));
        assert_eq!(parse("Sound 3 Off"), Ok(Command::Sound { number: Some(3), stop: Some(0.0) }));
        assert_eq!(parse("Sound Off Fade 4"), Ok(Command::Sound { number: None, stop: Some(4.0) }));
        assert!(parse("Sound").unwrap_err().0.contains("Sound <numéro>"));
        assert_eq!(parse("Video 2"), Ok(Command::Video { number: Some(2), stop: None }));
        assert_eq!(parse("vid 2 off fade 1.5"), Ok(Command::Video { number: Some(2), stop: Some(1.5) }));
        assert_eq!(parse("Video Off"), Ok(Command::Video { number: None, stop: Some(0.0) }));
        assert!(parse("Video").unwrap_err().0.contains("Video <numéro>"));
        assert_eq!(parse("ma 12"), Ok(Command::Macro(12)));
        assert_eq!(parse("Wait 2.5"), Ok(Command::Wait(2.5)));
        assert_eq!(
            parse(r#"Store Macro 3 "Ballet""#),
            Ok(Command::Store { object: Object::Macro(3), name: Some("Ballet".into()), fade: None, cue_only: false })
        );
        assert_eq!(parse(r#"Label Macro 3 "Noir""#), Ok(Command::Label { object: Object::Macro(3), name: "Noir".into() }));
        assert_eq!(parse("Delete Macro 3"), Ok(Command::Delete(Object::Macro(3))));
        assert!(parse("Wait").is_err());
    }

    #[test]
    fn block_and_unblock() {
        let cue = |s: &str| s.parse::<CueNumber>().unwrap();
        assert_eq!(parse("Block Cue 3"), Ok(Command::Block(cue("3"))));
        assert_eq!(parse("unbl cu 2.5"), Ok(Command::Unblock(cue("2.5"))));
        assert!(parse("Block 3").unwrap_err().0.contains("Block Cue"));
        assert_eq!(parse("b"), Ok(Command::Back(None)), "« b » reste Back");
    }

    #[test]
    fn assert_and_release() {
        assert_eq!(parse("Assert"), Ok(Command::Assert(None)));
        assert_eq!(parse("as exec 2.3"), Ok(Command::Assert(Some(ExecutorRef { page: Some(2), slot: 3 }))));
        assert_eq!(parse("Release"), Ok(Command::Release(None)));
        let Ok(Command::Release(Some(selection))) = parse("Fixture 1 Thru 2 Release") else { panic!() };
        assert_eq!(selection.items, [(true, Item::Range(fixture(1), fixture(2)))]);
        assert!(parse("Release 3").unwrap_err().0.contains("en trop"));
    }

    #[test]
    fn osc_messages() {
        let osc = |destination: &str, address: &str, args: Vec<OscArg>| {
            Ok(Command::Osc { destination: destination.into(), address: address.into(), args })
        };
        assert_eq!(parse(r#"Osc "Reaper" "/play""#), osc("Reaper", "/play", vec![]));
        assert_eq!(
            parse(r#"osc "Vidéo" "/layer/1" 3 0.5 -2 "fondu""#),
            osc("Vidéo", "/layer/1", vec![OscArg::Int(3), OscArg::Float(0.5), OscArg::Int(-2), OscArg::Text("fondu".into())])
        );
        assert!(parse(r#"Osc "Reaper" "play""#).is_err(), "l'adresse commence par /");
        assert!(parse("Osc").is_err());
        assert_eq!(parse("o"), Ok(Command::Off(None)), "« o » reste Off");
    }

    #[test]
    fn helpful_errors() {
        let err = |line| parse(line).unwrap_err().0;
        assert!(err("f 1").contains("ambigu"), "{}", err("f 1"));
        assert!(err("c").contains("ambigu"));
        assert!(err("Fixture 1 At 150").contains("hors limites"));
        assert!(err("Preset 9.1").contains("famille"));
        assert!(err("Preset 4").contains("famille.numéro"));
        assert!(err("12").contains("numéro seul"));
        assert!(err("Fixture 1 2").contains("+ ou -"));
        assert!(err("Fixture 1 At 50 60").contains("en trop"));
        assert!(err("Bonjour").contains("inconnu"));
    }
}
