//! Éventail (Fan) et ailes (Wings) : comment une plage de valeurs ou de temps se répartit
//! sur la sélection. Un seul réglage, partagé par `At 0 Thru 100`, `Delay 0 Thru 1` et la
//! frise des temps.

/// Forme de l'éventail, dans l'ordre de sélection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shape {
    /// De la première à la dernière.
    #[default]
    Linear,
    /// De la dernière à la première.
    Reverse,
    /// Le milieu au début de la plage, les bords à la fin (Fan Out de grandMA2).
    FromCenter,
    /// Les bords au début, le milieu à la fin (Fan In).
    ToCenter,
    /// Au hasard : un tirage, refait par `Fan 5` ou le bouton Hasard.
    Random,
}

impl Shape {
    pub const ALL: [Shape; 5] = [Shape::Linear, Shape::Reverse, Shape::FromCenter, Shape::ToCenter, Shape::Random];

    pub fn label(self) -> &'static str {
        match self {
            Shape::Linear => "Linéaire",
            Shape::Reverse => "Inversé",
            Shape::FromCenter => "Depuis le centre",
            Shape::ToCenter => "Vers le centre",
            Shape::Random => "Hasard",
        }
    }

    /// Numéro de la commande `Fan` (1 à 5).
    pub fn number(self) -> u32 {
        Shape::ALL.iter().position(|s| *s == self).unwrap_or(0) as u32 + 1
    }

    pub fn from_number(number: u32) -> Option<Shape> {
        Shape::ALL.get((number as usize).checked_sub(1)?).copied()
    }
}

/// Nombre d'ailes au plus.
pub const MAX_WINGS: u8 = 8;

/// Réglage de l'éventail : sa forme, et en combien d'ailes la sélection est coupée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spreading {
    pub shape: Shape,
    /// 1 : pas d'ailes. 2 et plus : la sélection est coupée en autant de blocs, et
    /// chacun rejoue la forme, une aile sur deux en miroir.
    pub wings: u8,
    /// Tirage du hasard.
    pub seed: u64,
}

impl Default for Spreading {
    fn default() -> Self {
        Self { shape: Shape::Linear, wings: 1, seed: 0x5eed }
    }
}

impl Spreading {
    /// Place de la cible `index` sur `count` dans la plage, de 0 (début) à 1 (fin).
    pub fn part(&self, index: usize, count: usize) -> f32 {
        if count <= 1 {
            return 0.0;
        }
        let wings = (self.wings.clamp(1, MAX_WINGS) as usize).min(count);
        // Blocs aussi égaux que possible : les premiers prennent le reste.
        let (size, extra) = (count / wings, count % wings);
        let (mut wing, mut start) = (0, 0);
        loop {
            let len = size + usize::from(wing < extra);
            if index < start + len || wing + 1 == wings {
                break;
            }
            start += len;
            wing += 1;
        }
        let len = size + usize::from(wing < extra);
        let local = index - start;
        let mut t = if len > 1 { local as f32 / (len - 1) as f32 } else { 0.0 };
        if wing % 2 == 1 && len > 1 {
            t = 1.0 - t;
        }
        match self.shape {
            Shape::Linear => t,
            Shape::Reverse => 1.0 - t,
            Shape::FromCenter => (t - 0.5).abs() * 2.0,
            Shape::ToCenter => 1.0 - (t - 0.5).abs() * 2.0,
            // Le tirage suit la place dans l'aile : les ailes en miroir restent symétriques.
            Shape::Random => {
                let position = (t * (len.max(2) - 1) as f32).round() as u64;
                draw(self.seed, position)
            }
        }
    }

    /// Nouveau tirage pour le hasard.
    pub fn reroll(&mut self) {
        self.seed = splitmix(self.seed);
    }

    pub fn describe(&self) -> String {
        let shape = self.shape.label().to_lowercase();
        match self.wings {
            0 | 1 => shape,
            n => format!("{shape}, {n} ailes"),
        }
    }

    pub fn is_default(&self) -> bool {
        self.shape == Shape::Linear && self.wings <= 1
    }
}

fn splitmix(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Valeur de 0 à 1, toujours la même pour un tirage et une place.
fn draw(seed: u64, position: u64) -> f32 {
    (splitmix(seed ^ position.wrapping_mul(0x9e37_79b9)) >> 40) as f32 / (1u64 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(shape: Shape, wings: u8, count: usize) -> Vec<f32> {
        let s = Spreading { shape, wings, seed: 7 };
        (0..count).map(|i| (s.part(i, count) * 100.0).round() / 100.0).collect()
    }

    #[test]
    fn shapes_and_wings() {
        assert_eq!(parts(Shape::Linear, 1, 5), [0.0, 0.25, 0.5, 0.75, 1.0]);
        assert_eq!(parts(Shape::Reverse, 1, 3), [1.0, 0.5, 0.0]);
        assert_eq!(parts(Shape::FromCenter, 1, 5), [1.0, 0.5, 0.0, 0.5, 1.0]);
        assert_eq!(parts(Shape::ToCenter, 1, 5), [0.0, 0.5, 1.0, 0.5, 0.0]);
        // Deux ailes : la seconde en miroir de la première.
        assert_eq!(parts(Shape::Linear, 2, 8), [0.0, 0.33, 0.67, 1.0, 1.0, 0.67, 0.33, 0.0]);
        // Trois ailes sur 7 : 3, 2, 2.
        assert_eq!(parts(Shape::Linear, 3, 7), [0.0, 0.5, 1.0, 1.0, 0.0, 0.0, 1.0]);
        assert_eq!(parts(Shape::Linear, 8, 3), [0.0, 0.0, 0.0], "plus d'ailes que de cibles : une par aile");
        let random = parts(Shape::Random, 2, 6);
        assert_eq!(random[..3], [random[5], random[4], random[3]], "le hasard reste symétrique entre ailes");
        assert!(random.iter().all(|v| (0.0..=1.0).contains(v)));
        assert_eq!(Shape::from_number(4), Some(Shape::ToCenter));
        assert_eq!(Shape::from_number(6), None);
    }
}
