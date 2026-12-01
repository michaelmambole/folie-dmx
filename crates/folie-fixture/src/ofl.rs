//! Import du format Open Fixture Library.
//!
//! Référence : <https://github.com/OpenLightingProject/open-fixture-library/blob/master/docs/fixture-format.md>.
//! Les matrices (appareils multi-instance) sont mises à plat : une cellule par tête,
//! dans l'ordre des canaux. Les canaux commutés prennent la fonction active à la valeur
//! par défaut du canal qui les commande. Un mode qui utilise une fonction non gérée
//! est écarté avec un avertissement ; les autres modes restent utilisables.

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;

use crate::model::{Attribute, Capability, CapabilityKind, FixtureType, Mode, Parameter};

#[derive(Debug, Error)]
pub enum OflError {
    #[error("JSON invalide : {0}")]
    Json(#[from] serde_json::Error),
    #[error("mode « {mode} » : canal inconnu « {channel} »")]
    UnknownChannel { mode: String, channel: String },
    #[error("mode « {mode} » : canal fin « {channel} » sans son canal grossier")]
    FineWithoutCoarse { mode: String, channel: String },
    #[error("mode « {mode} » : {feature} pas encore géré")]
    Unsupported { mode: String, feature: &'static str },
    #[error("canal « {channel} » : {message}")]
    InvalidChannel { channel: String, message: String },
    #[error("aucun mode utilisable : {0}")]
    NoUsableMode(String),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OflFixture {
    name: String,
    short_name: Option<String>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    available_channels: BTreeMap<String, OflChannel>,
    #[serde(default)]
    template_channels: BTreeMap<String, OflChannel>,
    matrix: Option<OflMatrix>,
    /// Roues (couleurs, gobos…) : leurs emplacements nomment les plages `WheelSlot`.
    #[serde(default)]
    wheels: BTreeMap<String, OflWheel>,
    modes: Vec<OflMode>,
}

#[derive(Deserialize)]
struct OflWheel {
    #[serde(default)]
    slots: Vec<OflSlot>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OflSlot {
    #[serde(rename = "type")]
    kind: String,
    name: Option<String>,
    #[serde(default)]
    colors: Vec<String>,
    color_temperature: Option<String>,
    /// Image du gobo : « gobos/rays », ou l'objet de la ressource dans une fiche exportée.
    resource: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OflMatrix {
    pixel_count: Option<[u32; 3]>,
    /// Clés par plan Z, ligne Y, colonne X ; `null` = pas de cellule.
    pixel_keys: Option<Vec<Vec<Vec<Option<String>>>>>,
    /// Dans l'ordre du fichier : c'est l'ordre des canaux pour `eachPixelGroup`.
    #[serde(default)]
    pixel_groups: OrderedKeys,
}

/// Clés d'un objet JSON dans l'ordre du fichier (`serde_json::Map` les trie).
#[derive(Default)]
struct OrderedKeys(Vec<String>);

impl<'de> Deserialize<'de> for OrderedKeys {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = OrderedKeys;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("un objet")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<OrderedKeys, A::Error> {
                let mut keys = Vec::new();
                while let Some((key, _)) = map.next_entry::<String, serde::de::IgnoredAny>()? {
                    keys.push(key);
                }
                Ok(OrderedKeys(keys))
            }
        }
        deserializer.deserialize_map(Visitor)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OflMatrixInsert {
    insert: String,
    repeat_for: Value,
    channel_order: String,
    /// `null` : canal inutilisé.
    template_channels: Vec<Option<String>>,
}

/// Cellules de la matrice avec leur position (x, y, z en partant de 1), et groupes de cellules.
struct Pixels {
    cells: Vec<(String, [u32; 3])>,
    groups: Vec<String>,
}

impl Pixels {
    fn new(matrix: Option<&OflMatrix>) -> Self {
        let Some(matrix) = matrix else {
            return Self { cells: Vec::new(), groups: Vec::new() };
        };
        let mut cells = Vec::new();
        match (&matrix.pixel_keys, matrix.pixel_count) {
            (Some(planes), _) => {
                for (z, plane) in planes.iter().enumerate() {
                    for (y, row) in plane.iter().enumerate() {
                        for (x, key) in row.iter().enumerate() {
                            if let Some(key) = key {
                                cells.push((key.clone(), [x as u32 + 1, y as u32 + 1, z as u32 + 1]));
                            }
                        }
                    }
                }
            }
            (None, Some(count)) => {
                // Clés générées par OFL : "3" sur un seul axe, "(x, y)" sur deux, "(x, y, z)" sur trois.
                let axes: Vec<usize> = (0..3).filter(|&a| count[a] > 1).collect();
                for z in 1..=count[2] {
                    for y in 1..=count[1] {
                        for x in 1..=count[0] {
                            let p = [x, y, z];
                            let key = match axes.as_slice() {
                                [] => "1".to_string(),
                                [a] => p[*a].to_string(),
                                [a, b] => format!("({}, {})", p[*a], p[*b]),
                                _ => format!("({x}, {y}, {z})"),
                            };
                            cells.push((key, p));
                        }
                    }
                }
            }
            (None, None) => {}
        }
        Self { cells, groups: matrix.pixel_groups.0.clone() }
    }

    fn keys(&self) -> impl Iterator<Item = &String> {
        self.cells.iter().map(|(key, _)| key)
    }

    /// Cellules dans l'ordre d'un `repeatFor` « eachPixelXYZ », « eachPixelYXZ »… :
    /// le premier axe varie le plus vite.
    fn ordered(&self, order: &str) -> Option<Vec<String>> {
        let mut cells: Vec<&(String, [u32; 3])> = self.cells.iter().collect();
        if order == "eachPixelABC" {
            cells.sort_by(|a, b| natural_cmp(&a.0, &b.0));
        } else {
            let axes: Vec<usize> = order
                .strip_prefix("eachPixel")?
                .chars()
                .map(|c| match c {
                    'X' => Some(0),
                    'Y' => Some(1),
                    'Z' => Some(2),
                    _ => None,
                })
                .collect::<Option<_>>()?;
            let [first, second, third] = axes[..] else { return None };
            cells.sort_by_key(|(_, p)| (p[third], p[second], p[first]));
        }
        Some(cells.into_iter().map(|(key, _)| key.clone()).collect())
    }
}

/// Ordre alphanumérique d'OFL : 1 < 2 < 10 < alice < bob.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    fn chunks(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.chars() {
            let digit = c.is_ascii_digit();
            match out.last_mut() {
                Some((d, text)) if *d == digit => text.push(c),
                _ => out.push((digit, c.to_string())),
            }
        }
        out
    }
    let (ca, cb) = (chunks(a), chunks(b));
    for (x, y) in ca.iter().zip(&cb) {
        let ord = match (x, y) {
            ((true, x), (true, y)) => x.parse::<u64>().unwrap_or(0).cmp(&y.parse::<u64>().unwrap_or(0)),
            ((false, x), (false, y)) => x.to_lowercase().cmp(&y.to_lowercase()),
            ((true, _), (false, _)) => std::cmp::Ordering::Less,
            ((false, _), (true, _)) => std::cmp::Ordering::Greater,
        };
        if ord.is_ne() {
            return ord;
        }
    }
    ca.len().cmp(&cb.len())
}

/// Ce que désigne un nom de canal utilisé dans un mode.
struct ChannelRef<'a> {
    channel: &'a OflChannel,
    /// Nom du canal grossier correspondant (concret, clé de cellule incluse).
    coarse: String,
    /// Nom sans la clé de cellule : "Dimmer" pour "Dimmer 3".
    base: String,
    /// Cellule ou groupe de cellules pilotés, pour un canal de matrice.
    head: Option<String>,
    /// 0 = grossier, 1 = fin, 2 = ultra-fin…
    level: usize,
}

fn template_base(template: &str) -> String {
    template.replace("$pixelKey", "").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Tous les noms de canaux concrets du fichier : canaux simples, canaux fins
/// et canaux de matrice générés pour chaque cellule et chaque groupe.
fn channel_refs<'a>(fixture: &'a OflFixture, pixels: &Pixels) -> HashMap<String, ChannelRef<'a>> {
    let mut refs = HashMap::new();
    fn add<'a>(
        refs: &mut HashMap<String, ChannelRef<'a>>,
        name: &str,
        channel: &'a OflChannel,
        base: String,
        head: Option<String>,
    ) {
        refs.insert(
            name.to_string(),
            ChannelRef { channel, coarse: name.into(), base: base.clone(), head: head.clone(), level: 0 },
        );
        for (i, alias) in channel.fine_channel_aliases.iter().enumerate() {
            let alias = match &head {
                Some(key) => alias.replace("$pixelKey", key),
                None => alias.clone(),
            };
            refs.insert(
                alias,
                ChannelRef { channel, coarse: name.into(), base: base.clone(), head: head.clone(), level: i + 1 },
            );
        }
    }
    for (name, channel) in &fixture.available_channels {
        add(&mut refs, name, channel, name.clone(), None);
    }
    // Canaux commutés : on retient la fonction active quand le canal qui les
    // commande est à sa valeur par défaut. Les autres fonctions viendront plus tard.
    let switches = default_switch_targets(fixture);
    for (controller, switch, target) in &switches {
        let base = format!("{switch} (selon {controller})");
        let Some(target) = target else {
            // Aucune fonction dans cette position du sélecteur.
            refs.insert(
                switch.clone(),
                ChannelRef { channel: &NO_FUNCTION, coarse: switch.clone(), base, head: None, level: 0 },
            );
            continue;
        };
        if let Some(channel) = fixture.available_channels.get(target) {
            add(&mut refs, switch, channel, base, None);
            continue;
        }
        // Canal fin commuté : « Gobo Rotation fine » -> « Gobo Rotation Angle fine »,
        // rattaché au canal commuté qui désigne « Gobo Rotation Angle ».
        for (coarse_name, channel) in &fixture.available_channels {
            let Some(level) = channel.fine_channel_aliases.iter().position(|a| a == target) else { continue };
            let coarse_switch = switches
                .iter()
                .find(|(c, _, t)| c == controller && t.as_deref() == Some(coarse_name.as_str()));
            // Sans canal commuté pour le grossier, c'est le canal lui-même (« Dimmer fine / Step
            // Duration » est le fin de « Dimmer » à la position par défaut).
            let (coarse, base) = match coarse_switch {
                Some((_, coarse_switch, _)) => (coarse_switch.clone(), format!("{coarse_switch} (selon {controller})")),
                None => (coarse_name.clone(), coarse_name.clone()),
            };
            refs.entry(switch.clone()).or_insert(ChannelRef { channel, coarse, base, head: None, level: level + 1 });
        }
    }
    for (template, channel) in &fixture.template_channels {
        for key in pixels.keys().chain(&pixels.groups) {
            add(&mut refs, &template.replace("$pixelKey", key), channel, template_base(template), Some(key.clone()));
        }
    }
    refs
}

/// Canal sans fonction, pour un canal commuté qui ne fait rien à la position par défaut.
static NO_FUNCTION: std::sync::LazyLock<OflChannel> = std::sync::LazyLock::new(|| OflChannel {
    fine_channel_aliases: Vec::new(),
    dmx_value_resolution: None,
    default_value: None,
    capability: Some(OflCapability {
        dmx_range: None,
        kind: "NoFunction".into(),
        comment: None,
        menu_click: None,
        extra: BTreeMap::new(),
    }),
    capabilities: None,
    turns_off: Vec::new(),
});

/// Pour chaque canal commuté : (canal qui le commande, canal commuté, canal réel actif par
/// défaut ; `None` = aucune fonction). Un canal commuté absent de la plage par défaut prend
/// la première fonction qui lui est donnée ailleurs.
fn default_switch_targets(fixture: &OflFixture) -> Vec<(String, String, Option<String>)> {
    let mut targets = Vec::new();
    for (controller_name, controller) in &fixture.available_channels {
        let Some(caps) = &controller.capabilities else { continue };
        let default = match &controller.default_value {
            Some(Value::Number(n)) => n.as_u64().unwrap_or(0) as u32,
            _ => 0,
        };
        let switches_of = |cap: &OflCapability| match cap.extra.get("switchChannels") {
            Some(Value::Object(map)) => Some(map.clone()),
            _ => None,
        };
        // Plage contenant la valeur par défaut, sinon la première.
        let active = caps
            .iter()
            .find(|c| c.dmx_range.is_some_and(|[a, b]| (a..=b).contains(&default)))
            .or(caps.first());
        let active = active.and_then(switches_of).unwrap_or_default();
        let mut names: Vec<String> = Vec::new();
        for cap in caps {
            for name in switches_of(cap).unwrap_or_default().keys() {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
        }
        for switch in names {
            let target = match active.get(&switch) {
                Some(value) => value.as_str().map(String::from),
                None => caps
                    .iter()
                    .filter_map(switches_of)
                    .find_map(|m| m.get(&switch).and_then(Value::as_str).map(String::from)),
            };
            targets.push((controller_name.clone(), switch, target));
        }
    }
    targets
}

/// Déroule une insertion de matrice en noms de canaux concrets (`None` : canal inutilisé).
fn expand_insert(insert: &OflMatrixInsert, pixels: &Pixels, mode: &str) -> Result<Vec<Option<String>>, OflError> {
    let unsupported = |feature| OflError::Unsupported { mode: mode.to_string(), feature };
    if insert.insert != "matrixChannels" {
        return Err(unsupported("ce type d'insertion"));
    }
    let keys: Vec<String> = match &insert.repeat_for {
        Value::String(order) if order == "eachPixelGroup" => pixels.groups.clone(),
        Value::String(order) => pixels.ordered(order).ok_or_else(|| unsupported("cet ordre de répétition"))?,
        Value::Array(list) => list.iter().filter_map(|k| k.as_str().map(String::from)).collect(),
        _ => return Err(unsupported("cet ordre de répétition")),
    };
    let concrete = |template: &Option<String>, key: &String| template.as_ref().map(|t| t.replace("$pixelKey", key));
    Ok(match insert.channel_order.as_str() {
        "perPixel" => keys
            .iter()
            .flat_map(|k| insert.template_channels.iter().map(move |t| concrete(t, k)))
            .collect(),
        "perChannel" => insert
            .template_channels
            .iter()
            .flat_map(|t| keys.iter().map(move |k| concrete(t, k)))
            .collect(),
        _ => return Err(unsupported("cet ordre de canaux")),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OflChannel {
    #[serde(default)]
    fine_channel_aliases: Vec<String>,
    dmx_value_resolution: Option<String>,
    default_value: Option<Value>,
    capability: Option<OflCapability>,
    capabilities: Option<Vec<OflCapability>>,
    /// Extension propre à Folie (ignorée par OFL) : canaux à mettre à 0 quand celui-ci sert.
    #[serde(default, rename = "folieTurnsOff")]
    turns_off: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OflCapability {
    dmx_range: Option<[u32; 2]>,
    #[serde(rename = "type")]
    kind: String,
    comment: Option<String>,
    menu_click: Option<String>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OflMode {
    name: String,
    short_name: Option<String>,
    channels: Vec<Value>,
}

/// Convertit un fichier OFL. `key` et `manufacturer` viennent de l'emplacement du fichier.
pub fn parse(json: &str, key: &str, manufacturer: &str) -> Result<FixtureType, OflError> {
    let fixture: OflFixture = serde_json::from_str(json)?;
    let pixels = Pixels::new(fixture.matrix.as_ref());
    let refs = channel_refs(&fixture, &pixels);

    let mut modes = Vec::new();
    let mut warnings = Vec::new();
    for mode in &fixture.modes {
        match parse_mode(mode, &refs, &pixels, &fixture) {
            Ok(mode) => modes.push(mode),
            Err(err) => warnings.push(err.to_string()),
        }
    }
    if modes.is_empty() {
        return Err(OflError::NoUsableMode(warnings.join(" ; ")));
    }

    Ok(FixtureType {
        key: key.to_string(),
        manufacturer: manufacturer.to_string(),
        short_name: fixture.short_name.unwrap_or_else(|| fixture.name.clone()),
        name: fixture.name,
        categories: fixture.categories,
        modes,
        warnings,
        ofl_source: json.to_string(),
        // Images embarquées (fiche exportée, importée de GDTF, ou recopiée dans un show).
        gobos: if json.contains("\"image\"") {
            serde_json::from_str(json).map(|v| crate::gobo::images_of(&v)).unwrap_or_default()
        } else {
            Default::default()
        },
    })
}

fn parse_mode(
    mode: &OflMode,
    refs: &HashMap<String, ChannelRef<'_>>,
    pixels: &Pixels,
    fixture: &OflFixture,
) -> Result<Mode, OflError> {
    // Liste à plat des canaux du mode, insertions de matrice déroulées.
    let mut names: Vec<Option<String>> = Vec::new();
    for entry in &mode.channels {
        match entry {
            Value::Null => names.push(None), // canal inutilisé
            Value::String(name) => names.push(Some(name.clone())),
            Value::Object(_) => {
                let insert: OflMatrixInsert = serde_json::from_value(entry.clone())?;
                names.extend(expand_insert(&insert, pixels, &mode.name)?);
            }
            _ => {
                return Err(OflError::Unsupported { mode: mode.name.clone(), feature: "ce type d'entrée" });
            }
        }
    }

    // Canal grossier -> décalage de chaque niveau de résolution.
    let mut offsets: BTreeMap<&str, Vec<Option<u16>>> = BTreeMap::new();
    for (offset, name) in names.iter().enumerate() {
        let Some(name) = name else { continue };
        let channel = refs
            .get(name)
            .ok_or_else(|| OflError::UnknownChannel { mode: mode.name.clone(), channel: name.clone() })?;
        let levels = offsets.entry(channel.coarse.as_str()).or_default();
        if levels.len() <= channel.level {
            levels.resize(channel.level + 1, None);
        }
        levels[channel.level] = Some(offset as u16);
    }

    let mut parameters = Vec::new();
    for (coarse, levels) in offsets {
        // Seuls les niveaux consécutifs depuis le grossier sont utilisables.
        let used: Vec<u16> = levels.iter().map_while(|o| *o).collect();
        if used.is_empty() {
            return Err(OflError::FineWithoutCoarse { mode: mode.name.clone(), channel: coarse.into() });
        }
        parameters.push((refs[coarse].head.clone(), parse_parameter(coarse, &refs[coarse], used, fixture)?));
    }
    parameters.sort_by_key(|(_, p)| p.offsets[0]);

    // Sous-fixtures dans l'ordre où elles apparaissent dans le mode.
    let mut heads: Vec<String> = Vec::new();
    let parameters = parameters
        .into_iter()
        .map(|(head, mut parameter)| {
            parameter.head = head.map(|key| match heads.iter().position(|h| *h == key) {
                Some(i) => i,
                None => {
                    heads.push(key);
                    heads.len() - 1
                }
            });
            parameter
        })
        .collect();

    Ok(Mode {
        name: mode.name.clone(),
        short_name: mode.short_name.clone().unwrap_or_else(|| mode.name.clone()),
        footprint: names.len() as u16,
        heads,
        parameters,
    })
}

fn parse_parameter(
    name: &str,
    reference: &ChannelRef<'_>,
    offsets: Vec<u16>,
    fixture: &OflFixture,
) -> Result<Parameter, OflError> {
    let channel = reference.channel;
    // Roue par défaut d'une plage : celle qui porte le nom du canal.
    let channel_key = fixture
        .available_channels
        .iter()
        .chain(&fixture.template_channels)
        .find(|(_, c)| std::ptr::eq(*c, channel))
        .map(|(key, _)| key.as_str())
        .unwrap_or(name);
    let wheels = Wheels { wheels: &fixture.wheels, channel: channel_key };
    let invalid = |message: String| OflError::InvalidChannel { channel: name.into(), message };

    let raw_caps: Vec<&OflCapability> = match (&channel.capability, &channel.capabilities) {
        (Some(cap), None) => vec![cap],
        (None, Some(caps)) if !caps.is_empty() => caps.iter().collect(),
        _ => return Err(invalid("ni « capability » ni « capabilities »".into())),
    };

    let resolution = value_resolution(channel, &raw_caps).map_err(invalid)?;
    let capabilities = raw_caps
        .iter()
        .map(|cap| {
            let range = match cap.dmx_range {
                Some([start, end]) => to_u16(start, resolution)..=to_u16_end(end, resolution),
                None => 0..=u16::MAX,
            };
            convert_capability(cap, range, &wheels)
        })
        .collect::<Vec<_>>();

    let default = match &channel.default_value {
        None => 0,
        Some(Value::Number(n)) => to_u16(n.as_u64().unwrap_or(0) as u32, resolution),
        Some(Value::String(s)) => percent(s)
            .map(|p| (p * u16::MAX as f32).round() as u16)
            .ok_or_else(|| invalid(format!("valeur par défaut illisible : {s}")))?,
        Some(other) => return Err(invalid(format!("valeur par défaut illisible : {other}"))),
    };

    Ok(Parameter {
        name: name.to_string(),
        base_name: reference.base.clone(),
        head: None,
        attribute: attribute_for(&reference.base, &capabilities),
        offsets,
        default,
        capabilities,
        turns_off: channel.turns_off.clone(),
    })
}

/// Résolution (en bits) dans laquelle sont exprimées les plages et la valeur par défaut.
fn value_resolution(channel: &OflChannel, caps: &[&OflCapability]) -> Result<u32, String> {
    if let Some(res) = &channel.dmx_value_resolution {
        return match res.as_str() {
            "8bit" => Ok(8),
            "16bit" => Ok(16),
            "24bit" => Ok(24),
            other => Err(format!("résolution inconnue : {other}")),
        };
    }
    // Sans indication explicite, on déduit la résolution des valeurs elles-mêmes.
    let max_range = caps.iter().filter_map(|c| c.dmx_range).map(|[_, end]| end).max().unwrap_or(0);
    let max_default = channel.default_value.as_ref().and_then(Value::as_u64).unwrap_or(0) as u32;
    Ok(match max_range.max(max_default) {
        0..=255 => 8,
        256..=65_535 => 16,
        _ => 24,
    })
}

fn to_u16(value: u32, resolution: u32) -> u16 {
    match resolution {
        8 => (value.min(255) as u16) << 8,
        16 => value.min(65_535) as u16,
        _ => (value >> 8).min(65_535) as u16,
    }
}

/// Fin de plage : une valeur 8 bits couvre tous les pas fins qu'elle contient.
fn to_u16_end(value: u32, resolution: u32) -> u16 {
    match resolution {
        8 => to_u16(value, 8) | 0xFF,
        _ => to_u16(value, resolution),
    }
}

fn percent(s: &str) -> Option<f32> {
    let p: f32 = s.strip_suffix('%')?.trim().parse().ok()?;
    Some((p / 100.0).clamp(0.0, 1.0))
}

fn text(extra: &BTreeMap<String, Value>, key: &str) -> Option<String> {
    extra.get(key).map(|v| match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    })
}

fn angle(extra: &BTreeMap<String, Value>) -> Option<(f32, f32)> {
    let parse = |key| -> Option<f32> { text(extra, key)?.strip_suffix("deg")?.trim().parse().ok() };
    Some((parse("angleStart")?, parse("angleEnd")?))
}

fn hex_color(s: &str) -> Option<[u8; 3]> {
    let s = s.strip_prefix('#')?;
    let v = u32::from_str_radix(s, 16).ok().filter(|_| s.len() == 6)?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

fn speed_text(extra: &BTreeMap<String, Value>) -> Option<String> {
    speed_between(extra, "speed")
}

fn color_name(color: &str) -> &str {
    match color {
        "Red" => "Rouge",
        "Green" => "Vert",
        "Blue" => "Bleu",
        "White" => "Blanc",
        "Amber" => "Ambre",
        "UV" => "UV",
        "Cyan" => "Cyan",
        "Magenta" => "Magenta",
        "Yellow" => "Jaune",
        "Lime" => "Lime",
        "Warm White" => "Blanc chaud",
        "Cold White" => "Blanc froid",
        other => other,
    }
}

fn convert_capability(cap: &OflCapability, range: std::ops::RangeInclusive<u16>, wheels: &Wheels) -> Capability {
    let extra = &cap.extra;
    if let Some((kind, label, resource)) = wheels.capability(cap) {
        // Fiches converties (QLC+, GDTF) : image portée par la plage elle-même.
        let resource = resource.or_else(|| extra.get("resource").and_then(crate::gobo::resource_key));
        let label = match &cap.comment {
            Some(comment) if !comment.eq_ignore_ascii_case(&label) => format!("{label} — {comment}"),
            _ => label,
        };
        return Capability {
            range,
            kind,
            label,
            hidden: cap.menu_click.as_deref() == Some("hidden"),
            angle: angle(extra),
            resource,
        };
    }
    let speed = speed_text(extra);
    let with_speed = |base: &str| match &speed {
        Some(s) => format!("{base} ({s})"),
        None => base.to_string(),
    };

    let (kind, base_label) = match cap.kind.as_str() {
        "NoFunction" => (CapabilityKind::NoFunction, "Aucune fonction".to_string()),
        "Intensity" => (CapabilityKind::Intensity, "Intensité".to_string()),
        "ShutterStrobe" => {
            let effect = text(extra, "shutterEffect").unwrap_or_default();
            let random = extra.get("randomTiming").and_then(Value::as_bool).unwrap_or(false);
            let mut label = match effect.as_str() {
                "Open" => "Ouvert".to_string(),
                "Closed" => "Fermé".to_string(),
                "Strobe" => "Strobe".to_string(),
                "Pulse" => "Pulse".to_string(),
                "RampUp" => "Pulse montant".to_string(),
                "RampDown" => "Pulse descendant".to_string(),
                "RampUpDown" => "Pulse montant/descendant".to_string(),
                "Lightning" => "Éclairs".to_string(),
                "Spikes" => "Pics".to_string(),
                "Burst" => "Rafales".to_string(),
                other => other.to_string(),
            };
            if random {
                label.push_str(" aléatoire");
            }
            (CapabilityKind::Shutter { effect, random }, with_speed(&label))
        }
        "ColorIntensity" => {
            let color = text(extra, "color").unwrap_or_default();
            let label = color_name(&color).to_string();
            (CapabilityKind::ColorIntensity(color), label)
        }
        "ColorPreset" => {
            let colors = extra
                .get("colors")
                .or_else(|| extra.get("colorsStart"))
                .and_then(Value::as_array)
                .map(|list| list.iter().filter_map(|c| c.as_str().and_then(hex_color)).collect())
                .unwrap_or_default();
            (CapabilityKind::ColorPreset { colors }, "Couleur".to_string())
        }
        "WheelSlot" => (CapabilityKind::Gobo, "Position de roue".to_string()),
        "ColorTemperature" => (CapabilityKind::ColorTemperature, "Température de couleur".into()),
        "Pan" => (CapabilityKind::Pan, "Pan".to_string()),
        "Tilt" => (CapabilityKind::Tilt, "Tilt".to_string()),
        "PanTiltSpeed" => (CapabilityKind::PanTiltSpeed, with_speed("Vitesse pan/tilt")),
        "Zoom" => (CapabilityKind::Zoom, "Zoom".to_string()),
        "Focus" => (CapabilityKind::Focus, "Focus".to_string()),
        "Iris" => (CapabilityKind::Iris, "Iris".to_string()),
        "Prism" => (CapabilityKind::Prism, with_speed("Prisme")),
        "Effect" => {
            let name = text(extra, "effectName")
                .or_else(|| text(extra, "effectPreset"))
                .unwrap_or_else(|| "Effet".into());
            (CapabilityKind::Effect, with_speed(&name))
        }
        "EffectSpeed" => (CapabilityKind::Effect, with_speed("Vitesse d'effet")),
        "EffectDuration" => {
            let duration = match (text(extra, "durationStart"), text(extra, "durationEnd")) {
                (Some(a), Some(b)) => format!("Durée d'effet ({a} à {b})"),
                _ => "Durée d'effet".to_string(),
            };
            (CapabilityKind::Effect, duration)
        }
        "Maintenance" => (CapabilityKind::Maintenance, "Maintenance".to_string()),
        other => (CapabilityKind::Other(other.to_string()), other.to_string()),
    };

    // Le commentaire du fichier est plus précis que notre libellé générique pour ces types.
    let label = match (&cap.comment, &kind) {
        (
            Some(comment),
            CapabilityKind::NoFunction
            | CapabilityKind::ColorPreset { .. }
            | CapabilityKind::Maintenance
            | CapabilityKind::PanTiltSpeed,
        ) => comment.clone(),
        (Some(comment), _) => format!("{base_label} — {comment}"),
        (None, _) => base_label,
    };

    Capability {
        range,
        kind,
        label,
        hidden: cap.menu_click.as_deref() == Some("hidden"),
        angle: angle(extra),
        resource: None,
    }
}

/// Roues de la fiche, vues depuis un canal.
struct Wheels<'a> {
    wheels: &'a BTreeMap<String, OflWheel>,
    /// Nom du canal : roue par défaut d'une plage qui n'en nomme pas.
    channel: &'a str,
}

/// Ce que désigne un numéro d'emplacement : un emplacement, ou un entre-deux (« 1.5 »).
struct SlotView {
    label: String,
    kind: CapabilityKind,
    resource: Option<String>,
}

impl Wheels<'_> {
    /// Plages de roue (`WheelSlot`, `WheelShake`, `WheelSlotRotation`, `WheelRotation`) :
    /// fonction, libellé en français et image du gobo. `None` pour les autres types.
    fn capability(&self, cap: &OflCapability) -> Option<(CapabilityKind, String, Option<String>)> {
        let extra = &cap.extra;
        let wheel_name = match extra.get("wheel") {
            Some(Value::String(name)) => name.as_str(),
            Some(Value::Array(names)) => names.first().and_then(Value::as_str).unwrap_or(self.channel),
            _ => self.channel,
        };
        let wheel = self.wheels.get(wheel_name);
        let number = |key: &str| extra.get(key).and_then(Value::as_f64);
        match cap.kind.as_str() {
            "WheelSlot" | "WheelShake" => {
                let view = match (number("slotNumber"), number("slotNumberStart"), number("slotNumberEnd")) {
                    (Some(n), _, _) => slot_view(wheel, n),
                    (None, Some(a), Some(b)) => {
                        let (a, b) = (slot_view(wheel, a), slot_view(wheel, b));
                        let kind = merge_kinds(a.kind, b.kind);
                        SlotView { label: format!("{} → {}", a.label, b.label), kind, resource: None }
                    }
                    _ => SlotView { label: "Position de roue".into(), kind: CapabilityKind::Gobo, resource: None },
                };
                if cap.kind == "WheelShake" {
                    let speed = speed_between(extra, "shakeSpeed");
                    let label = match speed {
                        Some(speed) => format!("Secousse {} ({speed})", view.label),
                        None => format!("Secousse {}", view.label),
                    };
                    return Some((view.kind, label, view.resource));
                }
                Some((view.kind, view.label, view.resource))
            }
            "WheelSlotRotation" => {
                let what = if wheel.is_some_and(is_color_wheel) { "Rotation de la couleur" } else { "Rotation du gobo" };
                let label = rotation_label(extra, what, "Indexation du gobo");
                Some((CapabilityKind::Other(cap.kind.clone()), label, None))
            }
            "WheelRotation" => {
                let label = rotation_label(extra, "Rotation de la roue", "Position de la roue");
                Some((CapabilityKind::Other(cap.kind.clone()), label, None))
            }
            _ => None,
        }
    }
}

/// Roue dont la plupart des emplacements sont des couleurs.
fn is_color_wheel(wheel: &OflWheel) -> bool {
    let colors = wheel.slots.iter().filter(|s| s.kind == "Color").count();
    colors * 2 > wheel.slots.len()
}

/// Emplacement `n` (à partir de 1) ; un numéro fractionnaire désigne l'entre-deux.
fn slot_view(wheel: Option<&OflWheel>, n: f64) -> SlotView {
    if n.fract() != 0.0 {
        let (a, b) = (slot_view(wheel, n.floor()), slot_view(wheel, n.ceil()));
        let kind = merge_kinds(a.kind, b.kind);
        return SlotView { label: format!("{} / {}", a.label, b.label), kind, resource: None };
    }
    let index = n as usize;
    let Some((wheel, slot)) = wheel.and_then(|w| Some((w, w.slots.get(index.checked_sub(1)?)?))) else {
        return SlotView { label: format!("Position {index}"), kind: CapabilityKind::Gobo, resource: None };
    };
    // Rang parmi les emplacements de même type : « Gobo 3 » est le troisième gobo.
    let rank = wheel.slots[..index].iter().filter(|s| s.kind == slot.kind).count();
    let resource = slot.resource.as_ref().and_then(crate::gobo::resource_key);
    let resource_name = resource.as_deref().and_then(|r| r.rsplit('/').next()).map(|r| r.replace('-', " "));
    let color_wheel = is_color_wheel(wheel);
    let (kind, generic) = match slot.kind.as_str() {
        "Open" if color_wheel => (CapabilityKind::ColorPreset { colors: vec![[255, 255, 255]] }, "Ouvert".to_string()),
        "Open" => (CapabilityKind::Gobo, "Ouvert".to_string()),
        "Closed" => (CapabilityKind::Gobo, "Fermé".to_string()),
        "Color" => {
            let colors = slot.colors.iter().filter_map(|c| hex_color(c)).collect();
            let name = slot.color_temperature.clone().unwrap_or_else(|| format!("Couleur {rank}"));
            (CapabilityKind::ColorPreset { colors }, name)
        }
        "Gobo" => (CapabilityKind::Gobo, format!("Gobo {rank}")),
        "Prism" => (CapabilityKind::Prism, "Prisme".to_string()),
        "Iris" => (CapabilityKind::Iris, "Iris".to_string()),
        "Frost" => (CapabilityKind::Gobo, "Frost".to_string()),
        "AnimationGoboStart" => (CapabilityKind::Gobo, "Gobo d'animation".to_string()),
        "AnimationGoboEnd" => (CapabilityKind::Gobo, "Fin du gobo d'animation".to_string()),
        other => (CapabilityKind::Gobo, other.to_string()),
    };
    let label = match (&slot.name, resource_name) {
        (Some(name), _) => name.clone(),
        (None, Some(image)) if slot.kind == "Gobo" => format!("{generic} ({image})"),
        _ => generic,
    };
    SlotView { label, kind, resource }
}

/// Deux emplacements vus ensemble : couleurs réunies, sinon gobo.
fn merge_kinds(a: CapabilityKind, b: CapabilityKind) -> CapabilityKind {
    match (a, b) {
        (CapabilityKind::ColorPreset { colors: mut a }, CapabilityKind::ColorPreset { colors: b }) => {
            a.extend(b);
            CapabilityKind::ColorPreset { colors: a }
        }
        (a, b) if a == b => a,
        _ => CapabilityKind::Gobo,
    }
}

/// Rotation : « Rotation du gobo (lent à rapide, horaire) », « Indexation du gobo (0° à 359°) ».
fn rotation_label(extra: &BTreeMap<String, Value>, rotation: &str, indexing: &str) -> String {
    if let Some((a, b)) = angle(extra) {
        return format!("{indexing} ({a}° à {b}°)");
    }
    match speed_between(extra, "speed") {
        Some(speed) if speed == "arrêt" => format!("{rotation} arrêtée"),
        Some(speed) => format!("{rotation} ({speed})"),
        None => rotation.to_string(),
    }
}

/// Vitesse en français : `<préfixe>Start` et `<préfixe>End`, ou `<préfixe>` seul.
fn speed_between(extra: &BTreeMap<String, Value>, prefix: &str) -> Option<String> {
    let start = text(extra, &format!("{prefix}Start"));
    let end = text(extra, &format!("{prefix}End"));
    match (start, end, text(extra, prefix)) {
        (Some(a), Some(b), _) => {
            let (a, b) = (speed_words(&a), speed_words(&b));
            // « lent horaire à rapide horaire » -> « lent à rapide, horaire ».
            let direction = |s: &str| s.rsplit_once(' ').map(|(w, d)| (w.to_string(), d.to_string()));
            match (direction(&a), direction(&b)) {
                (Some((wa, da)), Some((wb, db))) if da == db && (da == "horaire" || da == "antihoraire") => {
                    Some(format!("{wa} à {wb}, {da}"))
                }
                _ => Some(format!("{a} à {b}")),
            }
        }
        (_, _, Some(s)) => Some(speed_words(&s)),
        _ => None,
    }
}

/// « slow CCW » -> « lent antihoraire ».
fn speed_words(text: &str) -> String {
    text.split_whitespace()
        .map(|word| match word {
            "fast" => "rapide",
            "slow" => "lent",
            "stop" => "arrêt",
            "reverse" => "inverse",
            "CW" => "horaire",
            "CCW" => "antihoraire",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Attribut d'un canal : le type de plage le plus représenté, hors « aucune fonction ».
fn attribute_for(name: &str, capabilities: &[Capability]) -> Attribute {
    let mut counts: Vec<(Attribute, usize)> = Vec::new();
    for cap in capabilities {
        let attribute = match &cap.kind {
            CapabilityKind::NoFunction => continue,
            CapabilityKind::Intensity => Attribute::Dimmer,
            CapabilityKind::Shutter { .. } => Attribute::Shutter,
            CapabilityKind::ColorIntensity(color) => Attribute::ColorMix(color.clone()),
            CapabilityKind::ColorPreset { .. } => Attribute::ColorMacro,
            CapabilityKind::ColorTemperature => Attribute::ColorTemperature,
            CapabilityKind::Pan => Attribute::Pan,
            CapabilityKind::Tilt => Attribute::Tilt,
            CapabilityKind::PanTiltSpeed => Attribute::PanTiltSpeed,
            CapabilityKind::Zoom => Attribute::Zoom,
            CapabilityKind::Focus => Attribute::Focus,
            CapabilityKind::Iris => Attribute::Iris,
            CapabilityKind::Gobo => Attribute::Gobo,
            CapabilityKind::Prism => Attribute::Prism,
            CapabilityKind::Effect => Attribute::Effect,
            CapabilityKind::Maintenance => Attribute::Control,
            CapabilityKind::Other(_) => Attribute::Other(name.to_string()),
        };
        match counts.iter_mut().find(|(a, _)| *a == attribute) {
            Some((_, n)) => *n += 1,
            None => counts.push((attribute, 1)),
        }
    }
    // max_by_key garde le dernier ex aequo : on inverse pour garder le premier.
    counts
        .into_iter()
        .rev()
        .max_by_key(|(_, n)| *n)
        .map(|(a, _)| a)
        .unwrap_or_else(|| Attribute::Other(name.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::FeatureGroup;

    fn library_file(path: &str) -> String {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../library/");
        std::fs::read_to_string(format!("{root}{path}")).unwrap()
    }

    #[test]
    fn rush_mh6_wash_14_channels() {
        let json = library_file("martin/rush-mh-6-wash.json");
        let fixture = parse(&json, "martin/rush-mh-6-wash", "Martin").unwrap();
        let mode = &fixture.modes[0];
        assert_eq!(mode.footprint, 14);
        assert_eq!(mode.parameters.len(), 11);

        let names: Vec<_> = mode.parameters.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Shutter", "Dimmer", "Red", "Green", "Blue", "White", "Color Wheel", "Zoom", "Pan",
                "Tilt", "Fixture Control Settings"
            ]
        );

        let find = |name: &str| mode.parameters.iter().find(|p| p.name == name).unwrap();
        assert_eq!(find("Dimmer").offsets, [1, 2]);
        assert_eq!(find("Pan").offsets, [9, 10]);
        assert_eq!(find("Pan").attribute, Attribute::Pan);
        assert_eq!(find("Pan").default, 32_768); // 50 %
        assert_eq!(find("Shutter").default, 12 * 256);
        // Blanc par défaut : un simple « At 50 » allume (choix validé sur l'appareil).
        assert_eq!(find("Red").default, u16::MAX);
        assert_eq!(find("White").default, u16::MAX);
        assert_eq!(find("Shutter").attribute, Attribute::Shutter);
        assert_eq!(find("Color Wheel").attribute, Attribute::ColorMacro);
        assert_eq!(find("Fixture Control Settings").attribute.group(), FeatureGroup::Control);
        assert_eq!(find("Zoom").capabilities[0].angle, Some((60.0, 10.0)));

        // Couleur 1 : DMX 11 à 15, rouge pur.
        let wheel = find("Color Wheel");
        let red = wheel.capability_at(13 * 257).unwrap();
        assert_eq!(red.kind, CapabilityKind::ColorPreset { colors: vec![[255, 0, 0]] });
        assert_eq!(red.select_value() >> 8, 11);
    }

    #[test]
    fn rush_mh2_wash_from_ofl() {
        let json = library_file("martin/rush-mh-2-wash.json");
        let fixture = parse(&json, "martin/rush-mh-2-wash", "Martin").unwrap();
        let mode = &fixture.modes[0];
        assert_eq!(mode.footprint, 12);
        assert_eq!(mode.parameters.len(), 10);
        let shutter = &mode.parameters[0];
        assert_eq!(shutter.capability_at(0).unwrap().label, "Fermé");
    }

    /// Canaux commutés (forme des fiches Martin et Robe d'OFL) : le canal fin commuté suit
    /// son grossier, une position « null » ne fait rien, et un canal commuté absent de la
    /// plage par défaut prend la fonction donnée ailleurs.
    #[test]
    fn switched_channels_with_fine_and_null_targets() {
        let json = r#"{
            "name": "Commuté",
            "availableChannels": {
                "Gobo Wheel": { "defaultValue": 0, "capabilities": [
                    { "dmxRange": [0, 127], "type": "WheelSlot", "slotNumber": 1,
                      "switchChannels": { "Gobo Rotation": "Gobo Angle", "Gobo Rotation fine": "Gobo Angle fine", "Extra": null } },
                    { "dmxRange": [128, 255], "type": "WheelSlot", "slotNumber": 2,
                      "switchChannels": { "Gobo Rotation": "Gobo Speed", "Gobo Rotation fine": "Gobo Speed fine", "Extra": null, "Mode FX": "FX" } }
                ] },
                "Gobo Angle": { "fineChannelAliases": ["Gobo Angle fine"], "capability": { "type": "WheelSlotRotation", "angleStart": "0deg", "angleEnd": "360deg" } },
                "Gobo Speed": { "fineChannelAliases": ["Gobo Speed fine"], "capability": { "type": "WheelSlotRotation", "speedStart": "slow CW", "speedEnd": "fast CW" } },
                "FX": { "capability": { "type": "Effect", "effectName": "Chase" } }
            },
            "modes": [ { "name": "16 bits", "channels": ["Gobo Wheel", "Gobo Rotation", "Gobo Rotation fine", "Extra", "Mode FX"] } ]
        }"#;
        let fixture = parse(json, "test/commute", "Test").unwrap();
        assert!(fixture.warnings.is_empty(), "{:?}", fixture.warnings);
        let mode = &fixture.modes[0];
        assert_eq!(mode.footprint, 5);
        let find = |name: &str| mode.parameters.iter().find(|p| p.name == name).unwrap();
        assert_eq!(find("Gobo Rotation").offsets, [1, 2], "grossier puis fin");
        assert_eq!(find("Extra").capabilities[0].kind, CapabilityKind::NoFunction);
        assert_eq!(find("Mode FX").attribute, Attribute::Effect);
    }

    /// Matrice 2D : une tête par cellule, dans l'ordre du `repeatFor` ; groupes dans l'ordre du fichier.
    #[test]
    fn two_dimensional_matrix_is_flattened() {
        let json = r#"{
            "name": "Panneau",
            "matrix": { "pixelCount": [2, 2, 1], "pixelGroups": { "Haut": { "y": ["=1"] }, "Bas": { "y": ["=2"] } } },
            "availableChannels": {},
            "templateChannels": { "Dimmer $pixelKey": { "capability": { "type": "Intensity" } } },
            "modes": [
                { "name": "Pixels", "channels": [ { "insert": "matrixChannels", "repeatFor": "eachPixelYXZ",
                    "channelOrder": "perPixel", "templateChannels": ["Dimmer $pixelKey", null] } ] },
                { "name": "Groupes", "channels": [ { "insert": "matrixChannels", "repeatFor": "eachPixelGroup",
                    "channelOrder": "perPixel", "templateChannels": ["Dimmer $pixelKey"] } ] }
            ]
        }"#;
        let fixture = parse(json, "test/panneau", "Test").unwrap();
        assert!(fixture.warnings.is_empty(), "{:?}", fixture.warnings);
        let pixels = &fixture.modes[0];
        assert_eq!(pixels.footprint, 8, "un canal inutilisé par cellule");
        assert_eq!(pixels.heads, ["(1, 1)", "(1, 2)", "(2, 1)", "(2, 2)"], "Y varie le plus vite");
        assert_eq!(fixture.modes[1].heads, ["Haut", "Bas"]);
        assert_eq!(natural_cmp("2", "10"), std::cmp::Ordering::Less);
    }

    /// Fiche d'OFL livrée dans `library/ofl.zip`.
    fn bundled_ofl(key: &str) -> String {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../library/ofl.zip");
        crate::archive::Archive::open_file(std::path::Path::new(path)).unwrap().read(key).unwrap()
    }

    /// Roues d'une vraie fiche OFL : emplacements nommés d'après `wheels`, entre-deux,
    /// images de gobos, secousses, rotation des gobos et de la roue.
    #[test]
    fn wheels_of_varytec_hero_spot_230() {
        let fixture = parse(&bundled_ofl("varytec/hero-spot-230"), "varytec/hero-spot-230", "Varytec").unwrap();
        let mode = fixture.modes.iter().find(|m| m.name == "18-channel").unwrap();
        let find = |name: &str| mode.parameters.iter().find(|p| p.name == name).unwrap();
        let at = |name: &str, dmx: u16| find(name).capability_at(dmx * 257).unwrap().clone();

        // Roue de couleurs : c'est une couleur, plus une position de gobo.
        let colors = find("Color Wheel");
        assert_eq!(colors.attribute, Attribute::ColorMacro);
        assert_eq!(at("Color Wheel", 2).label, "Ouvert");
        assert_eq!(at("Color Wheel", 18).label, "Red");
        assert_eq!(at("Color Wheel", 9).label, "Ouvert / Red", "slotNumber 1.5");
        assert_eq!(at("Color Wheel", 35).label, "3000K");
        assert_eq!(at("Color Wheel", 150).label, "Rotation de la roue (rapide à lent, horaire)");
        assert_eq!(at("Color Wheel", 197).label, "Rotation de la roue arrêtée");

        // Roue de gobos : rang parmi les gobos, nom de l'image, et l'image gardée.
        let gobo = at("Gobo Wheel", 10);
        assert_eq!(gobo.kind, CapabilityKind::Gobo);
        assert_eq!(gobo.label, "Gobo 1 (5 fold swirl inverted)");
        assert_eq!(gobo.resource.as_deref(), Some("gobos/5-fold-swirl-inverted"));
        assert_eq!(at("Gobo Wheel", 3).label, "Ouvert");
        let shake = at("Gobo Wheel", 80);
        assert_eq!(shake.label, "Secousse Gobo 1 (5 fold swirl inverted) (lent à rapide)");
        assert_eq!(shake.resource.as_deref(), Some("gobos/5-fold-swirl-inverted"));
        assert_eq!(find("Gobo Wheel").attribute, Attribute::Gobo);

        // Rotation des gobos de l'autre roue.
        assert_eq!(at("Gobo Rotation", 3).label, "Rotation du gobo arrêtée");
        assert_eq!(at("Gobo Rotation", 20).label, "Indexation du gobo (0° à 359°)");
        assert_eq!(at("Gobo Rotation", 60).label, "Rotation du gobo (rapide à lent, horaire)");
        assert_eq!(at("Gobo Rotation", 200).label, "Rotation du gobo (lent à rapide, antihoraire)");
    }

    /// Positions qui défilent d'un emplacement à l'autre (`slotNumberStart`/`End`), couleurs
    /// réelles reprises de la roue (Martin MAC 250 Krypton).
    #[test]
    fn scrolling_color_wheel_of_mac_250_krypton() {
        let fixture = parse(&bundled_ofl("martin/mac-250-krypton"), "martin/mac-250-krypton", "Martin").unwrap();
        let wheel = fixture.modes[0].parameters.iter().find(|p| p.name == "Color Wheel").unwrap();
        let cap = wheel.capability_at(16 * 257).unwrap();
        assert_eq!(cap.label, "CTB → Yellow 603", "filtre CTB nommé par sa température");
        let yellow = [0xed, 0xe0, 0x4b];
        assert!(matches!(&cap.kind, CapabilityKind::ColorPreset { colors } if colors.contains(&yellow)));
    }

    #[test]
    fn fine_channel_without_coarse_is_rejected() {
        let json = r#"{
            "name": "Test",
            "availableChannels": { "Pan": { "fineChannelAliases": ["Pan fine"], "capability": { "type": "Pan" } } },
            "modes": [ { "name": "Fin seul", "channels": ["Pan fine"] } ]
        }"#;
        let err = parse(json, "t", "T").unwrap_err();
        assert!(matches!(&err, OflError::NoUsableMode(msg) if msg.contains("sans son canal grossier")));
    }

    #[test]
    fn invalid_mode_is_skipped_not_fatal() {
        let json = r#"{
            "name": "Test",
            "availableChannels": { "Dimmer": { "capability": { "type": "Intensity" } } },
            "modes": [
                { "name": "Bon", "channels": ["Dimmer"] },
                { "name": "Cassé", "channels": ["Inconnu"] }
            ]
        }"#;
        let fixture = parse(json, "t", "T").unwrap();
        assert_eq!(fixture.modes.len(), 1);
        assert_eq!(fixture.warnings.len(), 1);
    }

    #[test]
    fn sunstrip_matrix_modes() {
        let json = library_file("showtec/sunstrip-active-mkii.json");
        let fixture = parse(&json, "showtec/sunstrip-active-mkii", "Showtec").unwrap();
        assert!(fixture.warnings.is_empty(), "{:?}", fixture.warnings);
        let mode = |name: &str| fixture.modes.iter().find(|m| m.name == name).unwrap();

        let individual = mode("Individual");
        assert_eq!(individual.footprint, 10);
        assert_eq!(individual.heads, ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"]);
        let third = &individual.parameters[2];
        assert_eq!((third.name.as_str(), third.base_name.as_str()), ("Dimmer 3", "Dimmer"));
        assert_eq!((third.head, third.offsets.as_slice()), (Some(2), &[2u16][..]));
        assert_eq!(third.attribute, Attribute::Dimmer);

        assert_eq!(mode("Halves").heads, ["1/2", "2/2"]);
        assert_eq!(mode("Master").footprint, 1);
    }

    #[test]
    fn ledbeam_350_and_suprakolor_hd() {
        let json = library_file("robe/robin-ledbeam-350.json");
        let ledbeam = parse(&json, "robe/robin-ledbeam-350", "Robe").unwrap();
        let footprints: Vec<u16> = ledbeam.modes.iter().map(|m| m.footprint).collect();
        assert_eq!(footprints, [22, 16, 24]);
        let reduced = &ledbeam.modes[1];
        assert_eq!(reduced.parameters.len(), 14); // 16 canaux dont pan et tilt fins
        let red = reduced.parameters.iter().find(|p| p.name == "Red").unwrap();
        assert_eq!((red.offsets.as_slice(), red.default), (&[7u16][..], u16::MAX));

        let json = library_file("starway/suprakolor-hd.json");
        let supra = parse(&json, "starway/suprakolor-hd", "Starway").unwrap();
        assert_eq!(supra.modes[0].footprint, 12);
        let macros = &supra.modes[0].parameters[5];
        assert_eq!(macros.attribute, Attribute::ColorMacro);
        let yellow = macros.capability_at(40 * 257).unwrap();
        assert_eq!(yellow.kind, CapabilityKind::ColorPreset { colors: vec![[255, 255, 0]] });
    }

    #[test]
    fn servocolor_4k_with_switching_channel() {
        let json = library_file("starway/servo-color-4k.json");
        let fixture = parse(&json, "starway/servo-color-4k", "Starway").unwrap();
        let mode = fixture.modes.iter().find(|m| m.footprint == 20).unwrap();
        assert_eq!(mode.parameters.len(), 13); // 20 canaux dont 7 fins
        let speed = mode.parameters.iter().find(|p| p.name == "Effect Speed").unwrap();
        assert_eq!(speed.offsets, [18]);
        assert_eq!(speed.base_name, "Effect Speed (selon Virtual Color Wheel)");
        assert_eq!(speed.capabilities[0].label, "Durée d'effet (10s à 1s)");
        let dimmer = mode.parameters.iter().find(|p| p.name == "Dimmer").unwrap();
        assert_eq!(dimmer.offsets, [5, 6]);
    }
}