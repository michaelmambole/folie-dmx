//! Images de gobos : petites vignettes PNG rondes (64 × 64), clair où passe la lumière.
//!
//! Une image est désignée par une clé : « gobos/rays » (ressource d'Open Fixture Library),
//! « qlcplus/Robe/gobo00004 » (gobo de QLC+), « gdtf/<image> » (archive GDTF importée).
//!
//! Les images voyagent dans la fiche elle-même : la ressource d'un emplacement de roue
//! (`"resource": "gobos/rays"`) devient un objet qui porte l'image, comme dans les fiches
//! qu'exporte OFL. La fiche recopiée dans un show garde donc ses gobos. Les images livrées
//! avec Folie sont rangées dans `library/gobos.zip` (`<clé>.png`) et ajoutées aux fiches
//! de la bibliothèque quand on les lit.

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::{Arc, Mutex};

use base64::Engine;
use serde_json::{Value, json};

/// Archive des images livrées avec Folie.
pub const ARCHIVE_FILE: &str = "gobos.zip";
/// Côté d'une vignette, en pixels.
pub const SIZE: u32 = 64;
/// Une image ne pèse jamais plus que ça dans une fiche (avant base64).
const MAX_BYTES: usize = 64 * 1024;

/// Image PNG d'un gobo.
pub type Image = Arc<[u8]>;
/// Images d'une fiche, par clé.
pub type Images = BTreeMap<String, Image>;

/// Archive `gobos.zip` ouverte : les images sont lues à la demande.
pub struct Archive {
    zip: Mutex<zip::ZipArchive<Cursor<Vec<u8>>>>,
    cache: Mutex<HashMap<String, Option<Image>>>,
}

impl std::fmt::Debug for Archive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("gobo::Archive").finish_non_exhaustive()
    }
}

impl Archive {
    pub fn open(bytes: Vec<u8>) -> Result<Self, String> {
        let zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("archive de gobos illisible : {e}"))?;
        Ok(Self { zip: Mutex::new(zip), cache: Mutex::new(HashMap::new()) })
    }

    pub fn open_file(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{} : {e}", path.display()))?;
        Self::open(bytes).map_err(|e| format!("{} : {e}", path.display()))
    }

    /// Nombre d'images.
    pub fn len(&self) -> usize {
        self.zip.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Image de la clé, s'il y en a une.
    pub fn get(&self, key: &str) -> Option<Image> {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache
            .entry(key.to_string())
            .or_insert_with(|| {
                let mut zip = self.zip.lock().unwrap_or_else(|e| e.into_inner());
                let mut file = zip.by_name(&format!("{key}.png")).ok()?;
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes).ok()?;
                Some(bytes.into())
            })
            .clone()
    }
}

/// Fabrique `gobos.zip` : (clé, PNG).
pub fn pack(images: impl IntoIterator<Item = (String, Vec<u8>)>) -> Result<Vec<u8>, String> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    // Des PNG : déjà compressés.
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (key, png) in images {
        zip.start_file(format!("{key}.png"), options).map_err(|e| e.to_string())?;
        zip.write_all(&png).map_err(|e| e.to_string())?;
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

/// Clé d'une ressource : « gobos/rays », ou l'objet `{"key": …}` d'une ressource embarquée.
pub(crate) fn resource_key(value: &Value) -> Option<String> {
    match value {
        Value::String(key) => Some(key.clone()),
        Value::Object(object) => object.get("key").and_then(Value::as_str).map(String::from),
        _ => None,
    }
}

/// Image PNG portée par une ressource embarquée (`"image": {"mimeType", "data", "encoding"}`).
pub(crate) fn resource_image(value: &Value) -> Option<Image> {
    let image = value.get("image")?;
    if image.get("mimeType").and_then(Value::as_str) != Some("image/png") {
        return None;
    }
    let data = image.get("data")?.as_str()?;
    let bytes = match image.get("encoding").and_then(Value::as_str) {
        Some("base64") => base64::engine::general_purpose::STANDARD.decode(data).ok()?,
        _ => return None,
    };
    (bytes.len() <= MAX_BYTES && bytes.starts_with(b"\x89PNG")).then(|| bytes.into())
}

/// Ressource embarquée : la clé et l'image.
pub fn embedded_resource(key: &str, png: &[u8]) -> Value {
    json!({
        "key": key,
        "image": {
            "mimeType": "image/png",
            "data": base64::engine::general_purpose::STANDARD.encode(png),
            "encoding": "base64",
        },
    })
}

/// Toutes les ressources d'une fiche OFL : emplacements des roues, et plages de canaux
/// (fiches converties depuis QLC+ ou GDTF, qui n'ont pas toujours de roue).
fn resources_mut(fixture: &mut Value) -> Vec<&mut Value> {
    let mut out = Vec::new();
    let Value::Object(root) = fixture else { return out };
    for (section, value) in root.iter_mut() {
        match section.as_str() {
            "wheels" => {
                let Value::Object(wheels) = value else { continue };
                for wheel in wheels.values_mut() {
                    let Some(Value::Array(slots)) = wheel.get_mut("slots") else { continue };
                    out.extend(slots.iter_mut().filter_map(|s| s.get_mut("resource")));
                }
            }
            "availableChannels" | "templateChannels" => {
                let Value::Object(channels) = value else { continue };
                for channel in channels.values_mut() {
                    let Value::Object(channel) = channel else { continue };
                    for (name, caps) in channel.iter_mut() {
                        match (name.as_str(), caps) {
                            ("capability", cap) => out.extend(cap.get_mut("resource")),
                            ("capabilities", Value::Array(caps)) => {
                                out.extend(caps.iter_mut().filter_map(|c| c.get_mut("resource")))
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Ajoute à la fiche les images qu'elle désigne sans les porter. `None` si rien n'a changé
/// (aucune image désignée, ou aucune trouvée) : la fiche reste alors telle quelle.
pub fn embed(json: &str, lookup: impl Fn(&str) -> Option<Image>) -> Option<String> {
    if !json.contains("\"resource\"") {
        return None;
    }
    let mut fixture: Value = serde_json::from_str(json).ok()?;
    let mut changed = false;
    for resource in resources_mut(&mut fixture) {
        if resource_image(resource).is_some() {
            continue;
        }
        let Some(key) = resource_key(resource) else { continue };
        if let Some(png) = lookup(&key) {
            *resource = embedded_resource(&key, &png);
            changed = true;
        }
    }
    changed.then(|| serde_json::to_string_pretty(&fixture).ok()).flatten()
}

/// La fiche sans ses images (chaque ressource ramenée à sa clé) : pour comparer deux
/// versions d'une fiche sans tenir compte des images.
pub fn strip(fixture: &Value) -> Value {
    let mut fixture = fixture.clone();
    for resource in resources_mut(&mut fixture) {
        if let Some(key) = resource_key(resource) {
            *resource = Value::String(key);
        }
    }
    fixture
}

/// Images portées par la fiche.
pub(crate) fn images_of(fixture: &Value) -> Images {
    let mut fixture = fixture.clone();
    resources_mut(&mut fixture)
        .into_iter()
        .filter_map(|r| Some((resource_key(r)?, resource_image(r)?)))
        .collect()
}

/// Pixels RGBA d'une vignette : (largeur, hauteur, pixels), hors du disque transparent
/// (bord adouci sur un pixel).
pub fn decode(png: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    let mut rgba = image.into_raw();
    let (cx, cy) = ((width as f32 - 1.0) / 2.0, (height as f32 - 1.0) / 2.0);
    let radius = width.min(height) as f32 / 2.0;
    for (i, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i as u32 % width) as f32, (i as u32 / width) as f32);
        let coverage = (radius - ((x - cx).powi(2) + (y - cy).powi(2)).sqrt()).clamp(0.0, 1.0);
        pixel[3] = (f32::from(pixel[3]) * coverage).round() as u8;
    }
    Some((width, height, rgba))
}

/// Vignette d'une image de gobo quelconque : carrée, réduite à [`SIZE`], ramenée à la
/// convention de Folie (clair = lumière, sombre = métal). Le disque est découpé à
/// l'affichage ([`decode`]) ; autour, du noir.
///
/// Les images d'OFL et de QLC+ dessinent le métal en noir sur fond transparent ; celles des
/// archives GDTF sont en général blanches sur noir, sans transparence. Les deux reviennent
/// au même une fois posées sur du blanc. Une image en niveaux de gris est rangée comme
/// telle (trois fois plus légère).
pub fn thumbnail(png: &[u8]) -> Result<Vec<u8>, String> {
    let image = image::load_from_memory(png).map_err(|e| format!("image illisible : {e}"))?.into_rgba8();
    thumbnail_rgba(image.width(), image.height(), image.into_raw())
}

/// Comme [`thumbnail`], à partir de pixels RGBA.
pub fn thumbnail_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Vec<u8>, String> {
    let image = image::RgbaImage::from_raw(width, height, rgba).ok_or("taille d'image incohérente")?;
    // Carré centré.
    let side = width.max(height).max(1);
    let mut square = image::RgbaImage::new(side, side);
    image::imageops::overlay(&mut square, &image, i64::from((side - width) / 2), i64::from((side - height) / 2));
    let small = image::imageops::resize(&square, SIZE, SIZE, image::imageops::FilterType::Triangle);

    let center = (SIZE as f32 - 1.0) / 2.0;
    let radius = SIZE as f32 / 2.0 + 1.0;
    let mut out = image::RgbImage::new(SIZE, SIZE);
    let mut gray = true;
    for (x, y, pixel) in small.enumerate_pixels() {
        let [r, g, b, a] = pixel.0;
        let inside = ((x as f32 - center).powi(2) + (y as f32 - center).powi(2)).sqrt() <= radius;
        // Sur du blanc : le transparent laisse passer la lumière.
        let alpha = f32::from(a) / 255.0;
        let over_white = |c: u8| if inside { (f32::from(c) * alpha + 255.0 * (1.0 - alpha)).round() as u8 } else { 0 };
        let rgb = [over_white(r), over_white(g), over_white(b)];
        gray &= rgb[0].abs_diff(rgb[1]) <= 8 && rgb[1].abs_diff(rgb[2]) <= 8;
        out.put_pixel(x, y, image::Rgb(rgb));
    }
    let image = if gray {
        image::DynamicImage::ImageLuma8(image::imageops::grayscale(&out))
    } else {
        image::DynamicImage::ImageRgb8(out)
    };
    let mut png = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        &mut png,
        image::codecs::png::CompressionType::Best,
        image::codecs::png::FilterType::Adaptive,
    );
    image.write_with_encoder(encoder).map_err(|e| e.to_string())?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32, pixel: [u8; 4]) -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(width, height, image::Rgba(pixel));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(image).write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn thumbnails_are_round_and_light_where_light_passes() {
        // Métal noir opaque : sombre ; transparent : clair.
        for (pixel, expected) in [([0, 0, 0, 255], 0), ([0, 0, 0, 0], 255), ([255, 255, 255, 255], 255)] {
            let thumb = thumbnail(&png(300, 200, pixel)).unwrap();
            let (w, h, rgba) = decode(&thumb).unwrap();
            assert_eq!((w, h), (SIZE, SIZE));
            let at = |x: u32, y: u32| &rgba[((y * SIZE + x) * 4) as usize..][..4];
            assert_eq!(at(32, 32), [expected, expected, expected, 255]);
            assert_eq!(at(0, 0)[3], 0, "coin hors du disque transparent");
        }
        assert!(thumbnail(b"pas une image").is_err());
    }

    #[test]
    fn embeds_strips_and_reads_images() {
        let fixture = r#"{
            "name": "Spot",
            "wheels": {"Gobo Wheel": {"slots": [{"type": "Open"}, {"type": "Gobo", "resource": "gobos/rays"},
                                                 {"type": "Gobo", "resource": "gobos/absent"}]}},
            "availableChannels": {"Gobo": {"capabilities": [
                {"dmxRange": [0, 9], "type": "WheelSlot", "resource": "qlcplus/Robe/gobo00004"}]}},
            "modes": []
        }"#;
        let image: Image = png(4, 4, [1, 2, 3, 255]).into();
        let lookup = |key: &str| (key != "gobos/absent").then(|| image.clone());
        let embedded = embed(fixture, lookup).expect("images ajoutées");
        let value: Value = serde_json::from_str(&embedded).unwrap();
        let images = images_of(&value);
        assert_eq!(images.keys().collect::<Vec<_>>(), ["gobos/rays", "qlcplus/Robe/gobo00004"]);
        assert_eq!(images["gobos/rays"], image);
        assert_eq!(value["wheels"]["Gobo Wheel"]["slots"][2]["resource"], "gobos/absent", "clé gardée sans image");

        assert_eq!(strip(&value), serde_json::from_str::<Value>(fixture).unwrap());
        assert_eq!(embed(&embedded, lookup), None, "rien à ajouter la deuxième fois");
        assert_eq!(embed(r#"{"name": "Par"}"#, lookup), None);
    }

    #[test]
    fn archive_round_trip() {
        let bytes = pack([("gobos/rays".to_string(), png(2, 2, [0, 0, 0, 255]))]).unwrap();
        let archive = Archive::open(bytes).unwrap();
        assert_eq!(archive.len(), 1);
        assert!(archive.get("gobos/rays").is_some());
        assert!(archive.get("gobos/absent").is_none());
    }
}
