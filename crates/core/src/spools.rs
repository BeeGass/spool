//! Which spool fits which filament of a file.

use crate::view::{Need, Sliced, Source, View};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    Matches,
    OtherColour,
    /// The nozzle would be too cold or too hot for it, so it cannot be chosen.
    WrongMaterial,
    /// There is a spool, but nobody has said what is on it.
    Unknown,
    Empty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offer {
    pub source: Source,
    pub fit: Fit,
    pub grams: Option<u16>,
}

impl Fit {
    pub fn can_be_chosen(self) -> bool {
        matches!(self, Self::Matches | Self::OtherColour)
    }
}

pub fn fit(view: &View, need: &Need, source: Source) -> Fit {
    if view.side_of(source) != need.side {
        return Fit::WrongMaterial;
    }
    match view.spool(source) {
        None => Fit::Empty,
        Some(spool) if spool.kind.is_empty() => Fit::Unknown,
        Some(spool) if spool.kind != need.kind => Fit::WrongMaterial,
        Some(spool) if spool.colour.is_none_or(|c| c.matches(need.colour)) => Fit::Matches,
        Some(_) => Fit::OtherColour,
    }
}

/// Everything that can reach the nozzle this filament needs, in the order of the slots.
pub fn offers(view: &View, need: &Need) -> Vec<Offer> {
    view.sources(need.side)
        .into_iter()
        .map(|source| Offer {
            source,
            fit: fit(view, need, source),
            grams: view.spool(source).and_then(|spool| spool.grams),
        })
        .collect()
}

/// The spool that is proposed: the same material in the nearest colour. Among equals the one with less on
/// it that is still enough, so that opened spools are used up first.
pub fn propose(view: &View, need: &Need) -> Option<Source> {
    let far = |source: Source| {
        view.spool(source)
            .and_then(|spool| spool.colour)
            // In steps, so that two spools of the same colour count as equal.
            .map_or(0, |colour| (colour.distance(need.colour) * 25.0) as u32)
    };
    offers(view, need)
        .into_iter()
        .filter(|offer| offer.fit.can_be_chosen())
        .min_by_key(|offer| {
            let short = offer.grams.is_some_and(|grams| grams < need.grams());
            (far(offer.source), short, offer.grams.unwrap_or(u16::MAX))
        })
        .map(|offer| offer.source)
}

/// One spool for each filament, or `None` where nothing fits.
pub fn propose_all(view: &View, file: &Sliced) -> Vec<Option<Source>> {
    file.filaments
        .iter()
        .map(|need| propose(view, need))
        .collect()
}

/// The first filament of a file that asks more of its spool than is left on it: what it needs, what is left.
/// Only a warning, because the weight of a spool without a chip is an estimate.
pub fn may_run_out(view: &View, file: &Sliced, chosen: &[Source]) -> Option<(Source, u16, u16)> {
    chosen.iter().find_map(|&source| {
        let needs: u16 = file
            .filaments
            .iter()
            .zip(chosen)
            .filter(|(_, from)| **from == source)
            .map(|(need, _)| need.grams())
            .sum();
        let left = view.spool(source)?.grams?;
        (left < needs).then_some((source, needs, left))
    })
}
