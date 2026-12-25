use super::*;

/// The hook points. Each does nothing in Horizon.
impl Game<'_> {
    /// The `night_vision_scale` hook point.
    pub(in crate::game) fn native_night_vision_scale(&self, partial: f32, scale: &mut f32) {
        self.fire_night_vision_scale(partial, scale);
    }
}

#[cfg(test)]
mod tests {
    use horizon_client::effects::EffectInstance;
    use std::sync::{Arc, Mutex};

    struct Scale(Arc<Mutex<Option<f32>>>, Arc<Mutex<Vec<(f32, f32)>>>);

    #[mod_api::__subscriptions]
    impl mod_api::Hooks for Scale {
        fn night_vision_scale(
            &self,
            _: &dyn mod_api::ClientHost,
            event: &mut mod_api::NightVisionScaleEvent,
        ) {
            self.1.lock().unwrap().push((event.partial, event.scale));
            if let Some(scale) = *self.0.lock().unwrap() {
                event.scale = scale;
            }
        }
    }

    #[test]
    #[ignore = "daily"]
    fn night_vision_scale_reaches_the_lightmap_and_the_fog() {
        let answer = Arc::new(Mutex::new(None));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
            "night_vision",
            Box::new(Scale(answer.clone(), asked.clone())),
        )]
        .into();
        mod_platform::testing::with_mods(mods, || {
            super::super::super::native_entity_refs::tests::with_client_game(|game| {
                // Without the effect nothing is asked.
                assert_eq!(game.night_vision_intensity(0.0), 0.0);
                assert_eq!(game.fog_night_vision(), 0.0);
                assert!(asked.lock().unwrap().is_empty());

                // In the last ten seconds vanilla's flicker is what a mod is given.
                game.potions
                    .effects
                    .add(EffectInstance::new("night_vision", 100, 0));
                let flicker = game.night_vision_intensity(0.0);
                assert!((flicker - 0.7).abs() < 1e-4, "{flicker}");
                assert_eq!(*asked.lock().unwrap(), [(0.0, flicker)]);

                *answer.lock().unwrap() = Some(1.0);
                assert_eq!(game.night_vision_intensity(0.0), 1.0);
                assert_eq!(game.fog_night_vision(), 1.0);
                *answer.lock().unwrap() = Some(0.25);
                assert_eq!(game.night_vision_intensity(0.0), 0.25);
                assert_eq!(game.fog_night_vision(), 0.25);

                for bad in [f32::NAN, f32::INFINITY, -0.1, 1.5] {
                    *answer.lock().unwrap() = Some(bad);
                    assert_eq!(game.night_vision_intensity(0.0), flicker, "{bad}");
                }

                // Darkness keeps the fog's night vision off without asking.
                *answer.lock().unwrap() = Some(0.25);
                game.potions
                    .effects
                    .add(EffectInstance::new("darkness", 260, 0));
                asked.lock().unwrap().clear();
                assert_eq!(game.fog_night_vision(), 0.0);
                assert!(asked.lock().unwrap().is_empty());
                assert_eq!(game.night_vision_intensity(0.0), 0.25);
            });
        });
    }
}
