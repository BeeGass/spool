//! The materials that a spool without a chip can be set to, from the maker's own profiles and the manual.

use crate::view::DryAdvice;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Material {
    /// The printer's word for it.
    pub kind: &'static str,
    /// The maker's code for a spool of any other brand.
    pub code: &'static str,
    pub nozzle: [u16; 2],
    /// What the nozzle is heated to for loading.
    pub load: u16,
    pub bed: [u16; 2],
    pub dry: DryAdvice,
    /// The maker lists the AMS 2 Pro as a dryer for it.
    pub dries_here: bool,
}

const fn dry(degrees: u8) -> DryAdvice {
    DryAdvice { degrees, hours: 12 }
}

pub const ALL: [Material; 7] = [
    Material {
        kind: "PLA",
        code: "GFL99",
        nozzle: [190, 230],
        load: 220,
        bed: [55, 65],
        dry: dry(45),
        dries_here: true,
    },
    Material {
        kind: "PETG",
        code: "GFG99",
        nozzle: [220, 270],
        load: 250,
        bed: [65, 75],
        dry: dry(65),
        dries_here: true,
    },
    Material {
        kind: "ABS",
        code: "GFB99",
        nozzle: [240, 280],
        load: 270,
        bed: [90, 100],
        dry: dry(65),
        dries_here: false,
    },
    Material {
        kind: "ASA",
        code: "GFB98",
        nozzle: [240, 280],
        load: 260,
        bed: [90, 100],
        dry: dry(65),
        dries_here: false,
    },
    Material {
        kind: "TPU",
        code: "GFU99",
        nozzle: [200, 250],
        load: 225,
        bed: [35, 45],
        dry: dry(65),
        dries_here: true,
    },
    Material {
        kind: "PC",
        code: "GFC99",
        nozzle: [260, 290],
        load: 275,
        bed: [100, 110],
        dry: dry(65),
        dries_here: false,
    },
    Material {
        kind: "PA",
        code: "GFN99",
        nozzle: [240, 280],
        load: 260,
        bed: [90, 110],
        dry: dry(65),
        dries_here: false,
    },
];

/// The material behind the printer's word. `PLA-CF` and `PLA-S` behave like `PLA`, and an unknown word like
/// nothing at all.
pub fn find(kind: &str) -> Option<&'static Material> {
    let base = kind.split([' ', '-']).next().unwrap_or(kind);
    ALL.iter()
        .find(|m| m.kind == kind)
        .or_else(|| ALL.iter().find(|m| m.kind == base))
}

/// Whether it is a material that only holds up others and is taken off afterwards.
pub fn is_support(kind: &str) -> bool {
    kind.ends_with("-S") || kind.eq_ignore_ascii_case("support") || kind == "PVA" || kind == "BVOH"
}

/// `PLA`, or for support material the words for it.
pub fn said(kind: &str) -> &str {
    if kind.is_empty() {
        "Filament"
    } else if is_support(kind) {
        "support material"
    } else {
        kind
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variant_behaves_like_its_material() {
        assert_eq!(find("PLA-CF").map(|m| m.kind), Some("PLA"));
        assert_eq!(find("PETG").map(|m| m.code), Some("GFG99"));
        assert_eq!(find("PA6-CF").map(|m| m.kind), None);
        assert_eq!(find(""), None);
    }

    #[test]
    fn support_material_is_called_that() {
        assert_eq!(said("PLA-S"), "support material");
        assert_eq!(said("PETG"), "PETG");
    }
}
