//! The `night_vision_scale` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// How strongly night vision brightens the view (`GameRenderer.nightVisionScale`): asked
    /// while the local player has the effect, for the lightmap and again for the fog and sky
    /// color. `partial` is the frame's fraction of a tick.
    /// `scale` starts as vanilla's value: 1, or a flicker between 0.4 and 1 in the last ten
    /// seconds. Set it to 1 for no flicker, lower for a weaker effect. A value that is not
    /// finite or is outside 0..=1 keeps vanilla's. Conduit power's water vision does not ask.
    /// Darkness turns night vision off for the fog, so only the lightmap asks then.
    #[hook(
        side = "client",
        contract = "listen",
        neoforge = "none (NeoForge has no event for GameRenderer.nightVisionScale)",
        cancellable = false
    )]
    fn night_vision_scale();
}
