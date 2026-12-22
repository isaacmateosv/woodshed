//! The planner: from what the scout found and which engines are at hand to how the notes are
//! worked out. One small table, so that it can be read, tested and argued with. Every rule rests
//! on a result of `woodshed bench` (docs/ARCHITECTURE.md has the numbers).

use crate::engines::EngineId;
use crate::scout::{Scene, Tone};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotePlan {
    /// Woodshed's own listener
    Builtin,
    /// only the notes that the built-in listener and this engine both hear
    Agree(EngineId),
    /// this engine's notes, with the techniques the built-in listener finds on them
    Lead(EngineId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    pub notes: NotePlan,
    pub why: &'static str,
    /// who follows the beat; `None` for the built-in tracker
    pub beats: Option<EngineId>,
}

/// `notes`, `beats`: the best engine at hand for each, if any. A beat engine is always preferred:
/// it was better on every kind of recording tried, and says itself when it hears no beat.
pub fn plan(scene: &Scene, notes: Option<EngineId>, beats: Option<EngineId>) -> Plan {
    let (notes, why) = note_plan(scene, notes);
    Plan { notes, why, beats }
}

fn note_plan(scene: &Scene, engine: Option<EngineId>) -> (NotePlan, &'static str) {
    let Some(e) = engine else {
        return (NotePlan::Builtin, "no other engine installed for this part");
    };
    match (scene.tone, scene.band) {
        (Tone::Clean, false) => (NotePlan::Lead(e), "a clean guitar on its own: the trained engine hears it best"),
        // the careful choice wherever there is doubt: trusting one engine wrongly costs far more
        // than asking for agreement needlessly
        (Tone::Clean, true) => (NotePlan::Agree(e), "a band is playing: a note counts when both engines hear it"),
        (Tone::Driven, _) => (NotePlan::Agree(e), "a distorted guitar: a note counts when both engines hear it"),
        (Tone::Unsure, _) => (NotePlan::Agree(e), "the tone is unclear: a note counts when both engines hear it"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_engine_is_trusted_alone_only_on_a_clean_guitar_alone() {
        for tone in [Tone::Clean, Tone::Driven, Tone::Unsure] {
            for band in [false, true] {
                let s = Scene { tone, band, crest_db: 0.0, low_db: 0.0 };
                assert_eq!(plan(&s, None, None).notes, NotePlan::Builtin);
                let want = if tone == Tone::Clean && !band { NotePlan::Lead("x") } else { NotePlan::Agree("x") };
                assert_eq!(plan(&s, Some("x"), None).notes, want);
            }
        }
    }
}
