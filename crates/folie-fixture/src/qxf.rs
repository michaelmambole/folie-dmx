//! Import QLC+ : une fiche `.qxf` (XML de Q Light Controller Plus) est convertie en fiche
//! Open Fixture Library, le format de la bibliothèque, comme pour le GDTF.
//!
//! Gardé : modes, canaux et leurs plages, canaux fins (rattachés à leur grossier par le nom
//! ou le préréglage), couleurs des macros, valeurs par défaut.
//! Laissé de côté : cellules (`<Head>`, chaque canal reste un paramètre de la fixture),
//! alias de modes, caractéristiques physiques.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::gdtf::Converted;

type Node<'a, 'i> = roxmltree::Node<'a, 'i>;

/// Canal de la fiche QLC+.
struct Channel {
    name: String,
    preset: String,
    group: String,
    /// 1 : octet de poids faible (canal fin).
    byte: u8,
    colour: String,
    default: Option<u32>,
    capabilities: Vec<Cap>,
}

struct Cap {
    min: u32,
    max: u32,
    preset: String,
    res1: String,
    res2: String,
    text: String,
}

/// Lit une fiche `.qxf`.
pub fn convert(xml: &str) -> Result<Converted, String> {
    // Les fiches QLC+ commencent par `<!DOCTYPE FixtureDefinition>`.
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(xml.trim_start_matches('\u{feff}'), options)
        .map_err(|e| format!("XML invalide : {e}"))?;
    let root = doc.root_element();
    if !root.has_tag_name("FixtureDefinition") {
        return Err("pas d'élément FixtureDefinition : est-ce bien une fiche QLC+ ?".into());
    }
    let text = |n: Node, tag: &str| child(n, tag).and_then(|c| c.text()).unwrap_or_default().trim().to_string();
    let manufacturer = text(root, "Manufacturer");
    let name = text(root, "Model");
    if name.is_empty() {
        return Err("fiche QLC+ sans modèle".into());
    }
    let author = child(root, "Creator").map(|c| text(c, "Author")).unwrap_or_default();
    let mut warnings = Vec::new();

    let channels: Vec<Channel> = elements(root, "Channel").map(read_channel).collect();
    let by_name: BTreeMap<&str, usize> = channels.iter().enumerate().map(|(i, c)| (c.name.as_str(), i)).collect();

    // Modes : canaux par numéro (les trous restent inutilisés).
    let mut modes = Vec::new();
    let mut heads = false;
    for mode in elements(root, "Mode") {
        let mut slots: BTreeMap<u32, String> = BTreeMap::new();
        for channel in elements(mode, "Channel") {
            let number = channel.attribute("Number").and_then(|n| n.parse().ok()).unwrap_or(slots.len() as u32);
            let name = channel.text().unwrap_or_default().trim().to_string();
            if by_name.contains_key(name.as_str()) {
                slots.insert(number, name);
            }
        }
        heads |= elements(mode, "Head").count() > 1;
        let count = slots.keys().next_back().map_or(0, |n| n + 1);
        let list: Vec<Option<String>> = (0..count).map(|n| slots.get(&n).cloned()).collect();
        let mode_name = mode.attribute("Name").unwrap_or("Mode").trim().to_string();
        modes.push((mode_name, list));
    }
    if modes.is_empty() {
        return Err("fiche QLC+ sans mode".into());
    }
    if heads {
        warnings.push("cellules non reprises : chaque canal est un paramètre de la fixture".into());
    }

    // Canaux fins : rattachés à leur grossier, qui doit être présent dans chaque mode qui les utilise.
    let mut fine_of: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, channel) in channels.iter().enumerate() {
        if let Some(coarse) = coarse_for(channel, &channels, &by_name, &modes)
            && modes.iter().all(|(_, list)| {
                let has = |n: &str| list.iter().flatten().any(|c| c == n);
                !has(&channel.name) || has(&channels[coarse].name)
            })
        {
            fine_of.insert(i, coarse);
        }
    }

    let mut available = Map::new();
    for (i, channel) in channels.iter().enumerate() {
        if fine_of.contains_key(&i) {
            continue;
        }
        let mut object = Map::new();
        let fines: Vec<Value> =
            fine_of.iter().filter(|(_, c)| **c == i).map(|(f, _)| Value::from(channels[*f].name.clone())).collect();
        if !fines.is_empty() {
            object.insert("fineChannelAliases".into(), Value::Array(fines));
        }
        if let Some(default) = channel.default {
            object.insert("defaultValue".into(), default.into());
        }
        let caps = capabilities(channel);
        match caps.as_slice() {
            [single] => {
                let mut single = single.clone();
                if let Value::Object(map) = &mut single {
                    map.remove("dmxRange");
                }
                object.insert("capability".into(), single);
            }
            _ => {
                object.insert("capabilities".into(), Value::Array(caps));
            }
        }
        available.insert(channel.name.clone(), Value::Object(object));
    }

    let modes: Vec<Value> = modes
        .into_iter()
        .map(|(name, list)| {
            let channels: Vec<Value> = list.into_iter().map(|c| c.map_or(Value::Null, Value::from)).collect();
            json!({ "name": name, "channels": channels })
        })
        .collect();
    let mut fixture = Map::new();
    fixture.insert("name".into(), name.clone().into());
    fixture.insert("categories".into(), json!([category(&text(root, "Type"))]));
    let authors = if author.is_empty() { json!(["QLC+"]) } else { json!([author]) };
    fixture.insert("meta".into(), json!({ "authors": authors, "importPlugin": { "plugin": "qlcplus" } }));
    fixture.insert("comment".into(), "Convertie depuis une fiche QLC+ (.qxf) par Folie-DMX.".into());
    fixture.insert("availableChannels".into(), Value::Object(available));
    fixture.insert("modes".into(), Value::Array(modes));
    let ofl_json = serde_json::to_string_pretty(&Value::Object(fixture)).map_err(|e| e.to_string())?;
    Ok(Converted { manufacturer, name, ofl_json, warnings })
}

fn read_channel(node: Node) -> Channel {
    let group = child(node, "Group");
    Channel {
        name: node.attribute("Name").unwrap_or_default().trim().to_string(),
        preset: node.attribute("Preset").unwrap_or_default().to_string(),
        group: group.and_then(|g| g.text()).unwrap_or_default().trim().to_string(),
        byte: group.and_then(|g| g.attribute("Byte")).and_then(|b| b.parse().ok()).unwrap_or(0),
        colour: child(node, "Colour").and_then(|c| c.text()).unwrap_or_default().trim().to_string(),
        default: node.attribute("Default").and_then(|d| d.parse().ok()),
        capabilities: elements(node, "Capability")
            .map(|c| Cap {
                min: c.attribute("Min").and_then(|v| v.parse().ok()).unwrap_or(0),
                max: c.attribute("Max").and_then(|v| v.parse().ok()).unwrap_or(255),
                preset: c.attribute("Preset").unwrap_or_default().to_string(),
                res1: c.attribute("Res1").or(c.attribute("Res")).unwrap_or_default().to_string(),
                res2: c.attribute("Res2").unwrap_or_default().to_string(),
                text: c.text().unwrap_or_default().trim().to_string(),
            })
            .collect(),
    }
}

/// Grossier d'un canal fin : « Pan fine » -> « Pan », « PositionPanFine » -> « PositionPan »,
/// sinon le canal qui le précède dans un mode, s'il est du même groupe.
fn coarse_for(
    channel: &Channel,
    channels: &[Channel],
    by_name: &BTreeMap<&str, usize>,
    modes: &[(String, Vec<Option<String>>)],
) -> Option<usize> {
    let fine = channel.byte == 1 || channel.preset.ends_with("Fine");
    if !fine {
        return None;
    }
    let lower = channel.name.to_lowercase();
    for suffix in [" fine", "fine", " lsb", " 16bit", " 16-bit"] {
        if let Some(stem) = lower.strip_suffix(suffix) {
            let stem = stem.trim_end_matches([' ', '-', '_']);
            if let Some((_, &i)) = by_name.iter().find(|(n, _)| n.to_lowercase() == stem) {
                return Some(i);
            }
        }
    }
    if let Some(coarse) = channel.preset.strip_suffix("Fine")
        && let Some(i) = channels.iter().position(|c| c.preset == coarse)
    {
        return Some(i);
    }
    for (_, list) in modes {
        let names: Vec<&str> = list.iter().map(|c| c.as_deref().unwrap_or_default()).collect();
        if let Some(pos) = names.iter().position(|n| *n == channel.name)
            && pos > 0
            && let Some(&i) = by_name.get(names[pos - 1])
            && channels[i].byte == 0
            && channels[i].group == channel.group
        {
            return Some(i);
        }
    }
    None
}

/// Plages du canal, au format OFL.
fn capabilities(channel: &Channel) -> Vec<Value> {
    if channel.capabilities.is_empty() {
        let mut cap = channel_capability(channel);
        cap.insert("dmxRange".into(), json!([0, 255]));
        return vec![Value::Object(cap)];
    }
    let mut caps: Vec<&Cap> = channel.capabilities.iter().collect();
    caps.sort_by_key(|c| c.min);
    caps.into_iter()
        .filter(|c| c.min <= c.max && c.max <= 255)
        .map(|c| {
            let mut object = range_capability(channel, c);
            object.insert("dmxRange".into(), json!([c.min, c.max]));
            if !c.text.is_empty() && !object.contains_key("comment") {
                object.insert("comment".into(), c.text.clone().into());
            }
            Value::Object(object)
        })
        .collect()
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// Fonction d'un canal sans plages, d'après son préréglage ou son groupe.
fn channel_capability(channel: &Channel) -> Map<String, Value> {
    let preset = channel.preset.trim_end_matches("Fine");
    let name = channel.name.to_lowercase();
    if let Some(color) = preset.strip_prefix("Intensity") {
        return object(match color {
            "MasterDimmer" | "Dimmer" => json!({ "type": "Intensity" }),
            "Hue" | "Saturation" | "Lightness" | "Value" => json!({ "type": "Generic", "comment": color }),
            other => json!({ "type": "ColorIntensity", "color": color_name(other) }),
        });
    }
    let speed = |p: &str| {
        if p.ends_with("FastSlow") {
            json!({ "type": "PanTiltSpeed", "speedStart": "fast", "speedEnd": "slow" })
        } else {
            json!({ "type": "PanTiltSpeed", "speedStart": "slow", "speedEnd": "fast" })
        }
    };
    object(match preset {
        "PositionPan" | "PositionXAxis" => json!({ "type": "Pan" }),
        "PositionTilt" | "PositionYAxis" => json!({ "type": "Tilt" }),
        p if p.starts_with("Speed") => speed(p),
        "ColorMacro" | "ColorWheel" => json!({ "type": "ColorPreset" }),
        "ColorCTOMixer" | "ColorCTCMixer" | "ColorCTBMixer" => json!({ "type": "ColorTemperature" }),
        "GoboWheel" | "GoboIndex" => json!({ "type": "WheelSlot" }),
        p if p.starts_with("ShutterStrobe") => json!({ "type": "ShutterStrobe", "shutterEffect": "Strobe" }),
        p if p.starts_with("ShutterIris") => json!({ "type": "Iris" }),
        p if p.starts_with("BeamFocus") => json!({ "type": "Focus" }),
        p if p.starts_with("BeamZoom") => json!({ "type": "Zoom" }),
        p if p.starts_with("Prism") => json!({ "type": "Prism" }),
        "NoFunction" => json!({ "type": "NoFunction" }),
        _ => match channel.group.as_str() {
            "Intensity" if !channel.colour.is_empty() && channel.colour != "Generic" => {
                json!({ "type": "ColorIntensity", "color": color_name(&channel.colour) })
            }
            "Intensity" => json!({ "type": "Intensity" }),
            "Pan" => json!({ "type": "Pan" }),
            "Tilt" => json!({ "type": "Tilt" }),
            "Speed" if name.contains("pan") || name.contains("tilt") || name.contains("p/t") => speed(""),
            "Speed" => json!({ "type": "EffectSpeed", "speedStart": "slow", "speedEnd": "fast" }),
            "Colour" => json!({ "type": "ColorPreset" }),
            "Gobo" => json!({ "type": "WheelSlot" }),
            "Shutter" => json!({ "type": "ShutterStrobe", "shutterEffect": "Strobe" }),
            "Prism" => json!({ "type": "Prism" }),
            "Beam" => beam(&name),
            "Effect" => json!({ "type": "Effect", "effectName": channel.name }),
            "Maintenance" => json!({ "type": "Maintenance" }),
            "Nothing" => json!({ "type": "NoFunction" }),
            _ => json!({ "type": "Generic" }),
        },
    })
}

fn beam(text: &str) -> Value {
    if text.contains("zoom") {
        json!({ "type": "Zoom" })
    } else if text.contains("focus") {
        json!({ "type": "Focus" })
    } else if text.contains("iris") {
        json!({ "type": "Iris" })
    } else {
        json!({ "type": "Generic" })
    }
}

/// Fonction d'une plage, d'après son préréglage, sinon d'après le canal et son texte.
fn range_capability(channel: &Channel, cap: &Cap) -> Map<String, Value> {
    let text = cap.text.to_lowercase();
    let shutter = |effect: &str| json!({ "type": "ShutterStrobe", "shutterEffect": effect });
    let colors: Vec<Value> = [&cap.res1, &cap.res2]
        .into_iter()
        .filter(|c| c.len() == 7 && c.starts_with('#'))
        .map(|c| Value::from(c.clone()))
        .collect();
    let value = match cap.preset.as_str() {
        "ColorMacro" | "ColorDoubleMacro" => json!({ "type": "ColorPreset", "colors": colors }),
        "GoboMacro" | "GoboShakeMacro" => json!({ "type": "WheelSlot" }),
        "ShutterOpen" => shutter("Open"),
        "ShutterClose" => shutter("Closed"),
        p if p.starts_with("StrobeRandom") => json!({ "type": "ShutterStrobe", "shutterEffect": "Strobe", "randomTiming": true }),
        p if p.starts_with("Strobe") => shutter("Strobe"),
        p if p.starts_with("Pulse") => shutter("Pulse"),
        p if p.starts_with("RampUp") => shutter("RampUp"),
        p if p.starts_with("RampDown") => shutter("RampDown"),
        p if p.starts_with("Reset") || p.starts_with("Lamp") => json!({ "type": "Maintenance" }),
        "PrismEffectOn" => json!({ "type": "Prism" }),
        "PrismEffectOff" | "NoFunction" => json!({ "type": "NoFunction" }),
        _ => match channel.group.as_str() {
            "Colour" if !colors.is_empty() => json!({ "type": "ColorPreset", "colors": colors }),
            "Shutter" if text.contains("open") || text == "on" => shutter("Open"),
            "Shutter" if text.contains("close") || text.contains("blackout") || text == "off" => shutter("Closed"),
            "Shutter" if text.contains("pulse") => shutter("Pulse"),
            "Shutter" if text.contains("strob") || text.contains("flash") => shutter("Strobe"),
            "Shutter" => json!({ "type": "Generic" }),
            "Beam" => beam(&format!("{} {text}", channel.name.to_lowercase())),
            "Effect" => json!({ "type": "Effect", "effectName": cap.text }),
            "Prism" if text.contains("no prism") || text == "off" || text == "open" => json!({ "type": "NoFunction" }),
            "Nothing" => json!({ "type": "NoFunction" }),
            _ if text == "no function" || text == "nothing" => json!({ "type": "NoFunction" }),
            _ => Value::Object(channel_capability(channel)),
        },
    };
    let mut value = object(value);
    // Image du gobo (« Robe/gobo00004.svg », dans resources/gobos de QLC+) : la plage la
    // porte elle-même, une fiche QLC+ n'ayant pas de roue (voir `gobo`).
    if value.get("type").and_then(Value::as_str) == Some("WheelSlot")
        && let Some(stem) = cap.res1.strip_suffix(".svg").or_else(|| cap.res1.strip_suffix(".png"))
        && !stem.is_empty()
        && !stem.contains("..")
    {
        value.insert("resource".into(), json!(format!("qlcplus/{stem}")));
    }
    value
}

/// « Red » -> « Red », « WarmWhite » -> « Warm White », « UV » -> « UV ».
fn color_name(color: &str) -> String {
    let mut out = String::new();
    let mut previous_upper = true;
    for c in color.chars() {
        if c.is_uppercase() && !previous_upper {
            out.push(' ');
        }
        previous_upper = c.is_uppercase();
        out.push(c);
    }
    out
}

/// Type QLC+ -> catégorie OFL.
fn category(kind: &str) -> &'static str {
    match kind {
        "Color Changer" => "Color Changer",
        "Moving Head" => "Moving Head",
        "Scanner" => "Scanner",
        "Flower" => "Flower",
        "Dimmer" => "Dimmer",
        "Strobe" => "Strobe",
        "Laser" => "Laser",
        "Smoke" => "Smoke",
        "Hazer" => "Hazer",
        "Fan" => "Fan",
        "Effect" => "Effect",
        "LED Bar (Beams)" | "LED Bar (Pixels)" => "Pixel Bar",
        _ => "Other",
    }
}

fn child<'a, 'i>(node: Node<'a, 'i>, tag: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| n.has_tag_name(tag))
}

fn elements<'a, 'i: 'a>(node: Node<'a, 'i>, tag: &'a str) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    node.children().filter(move |n| n.has_tag_name(tag))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Attribute, CapabilityKind, ofl};

    const PAR: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE FixtureDefinition>
<FixtureDefinition xmlns="http://www.qlcplus.org/FixtureDefinition">
 <Creator><Name>Q Light Controller Plus</Name><Version>4.12.8</Version><Author>Quelqu'un</Author></Creator>
 <Manufacturer>Acme</Manufacturer>
 <Model>Spot Essai</Model>
 <Type>Moving Head</Type>
 <Channel Name="Pan" Preset="PositionPan"/>
 <Channel Name="Pan fine" Preset="PositionPanFine"/>
 <Channel Name="Dimmer" Preset="IntensityMasterDimmer"/>
 <Channel Name="Shutter">
  <Group Byte="0">Shutter</Group>
  <Capability Min="0" Max="7" Preset="ShutterClose">Closed</Capability>
  <Capability Min="8" Max="15" Preset="ShutterOpen">Open</Capability>
  <Capability Min="16" Max="255" Preset="StrobeSlowToFast">Strobe slow to fast</Capability>
 </Channel>
 <Channel Name="Colors">
  <Group Byte="0">Colour</Group>
  <Capability Min="0" Max="127" Preset="ColorMacro" Res1="#ffffff">White</Capability>
  <Capability Min="128" Max="255" Preset="ColorMacro" Res1="#ff0000">Red</Capability>
 </Channel>
 <Channel Name="Red" Preset="IntensityRed"/>
 <Mode Name="Standard">
  <Channel Number="0">Pan</Channel>
  <Channel Number="1">Pan fine</Channel>
  <Channel Number="2">Dimmer</Channel>
  <Channel Number="3">Shutter</Channel>
  <Channel Number="4">Colors</Channel>
 </Mode>
 <Mode Name="Basic">
  <Channel Number="0">Dimmer</Channel>
  <Channel Number="2">Red</Channel>
 </Mode>
</FixtureDefinition>"##;

    #[test]
    fn converts_a_qlcplus_fixture() {
        let converted = convert(PAR).unwrap();
        assert_eq!((converted.manufacturer.as_str(), converted.name.as_str()), ("Acme", "Spot Essai"));
        let fixture = ofl::parse(&converted.ofl_json, "acme/spot-essai", "Acme").unwrap();
        assert!(fixture.warnings.is_empty(), "{:?}", fixture.warnings);
        let standard = &fixture.modes[0];
        assert_eq!(standard.footprint, 5);
        let find = |name: &str| standard.parameters.iter().find(|p| p.name == name).unwrap();
        assert_eq!(find("Pan").offsets, [0, 1], "le fin suit son grossier");
        assert_eq!(find("Dimmer").attribute, Attribute::Dimmer);
        assert_eq!(find("Shutter").attribute, Attribute::Shutter);
        assert!(matches!(&find("Shutter").capability_at(10 * 257).unwrap().kind, CapabilityKind::Shutter { effect, .. } if effect == "Open"));
        let red = find("Colors").capability_at(200 * 257).unwrap();
        assert_eq!(red.kind, CapabilityKind::ColorPreset { colors: vec![[255, 0, 0]] });
        let basic = &fixture.modes[1];
        assert_eq!(basic.footprint, 3, "canal 1 inutilisé");
        assert_eq!(basic.parameters[1].attribute, Attribute::ColorMix("Red".into()));
    }

    #[test]
    fn rejects_other_xml() {
        assert!(convert("<GDTF/>").unwrap_err().contains("FixtureDefinition"));
        assert!(convert("pas du XML").is_err());
    }
}
