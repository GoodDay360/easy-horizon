//! A player's spear on the Ender Dragon (`Player.stabAttack`): the jab stabs
//! its parts, the charge the dragon itself.
use super::{Game, dragon::Hurt};
use horizon_client::{first_person::Hand, mobs::DamageKind};

const KIND: &str = "minecraft:ender_dragon";

impl Game<'_> {
    /// `Player.stabAttack` on the dragon's part `part` (its id in
    /// `special_targets`): whether it was affected. A part is no
    /// `LivingEntity`: `causeExtraKnockback` moves only the part, which the
    /// dragon's next tick puts back, and slows the attacker down.
    pub(super) fn stab_dragon_part(
        &mut self,
        part: u32,
        base_damage: f32,
        deals_damage: bool,
        deals_knockback: bool,
        hand: Hand,
    ) -> bool {
        let Some((dragon, index)) = self.hit_dragon_part(part) else {
            return false;
        };
        let (dragon_id, area) = (dragon.id, dragon.part_boxes()[index]);
        let entity = dragon_id as i32 + 1 + index as i32;
        let (lo, hi) = (area.min_position(), area.max_position());
        let feet = [(lo.x + hi.x) / 2.0, lo.y, (lo.z + hi.z) / 2.0];
        if self.dragon_stab_canceled(entity, feet) {
            return false;
        }
        let Some((hurt, magic)) =
            self.hurt_stabbed_dragon(dragon_id, part, base_damage, deals_damage, hand)
        else {
            return false;
        };
        if deals_knockback {
            self.special_attack_slowdown(0.4);
            let strength = self.dragon_stab_knockback(dragon_id);
            self.special_attack_slowdown(strength);
        }
        if !hurt && !deals_knockback {
            return false;
        }
        if magic {
            let (width, height) = (hi.x - lo.x, hi.y - lo.y);
            self.critical_hit(self.lan_acting, entity, feet, width, height, true);
        }
        // `setLastHurtMob` forgets the last one for a target that isn't living.
        self.set_player_hurt_target(None);
        self.dragon_stab_wear(dragon_id, hurt);
        true
    }

    /// `Player.stabAttack` on the dragon `id` itself, whose body takes the
    /// damage (`EnderDragon.hurtServer`): whether it was affected.
    pub(super) fn stab_dragon(
        &mut self,
        id: u32,
        base_damage: f32,
        deals_damage: bool,
        deals_knockback: bool,
        hand: Hand,
    ) -> bool {
        let Some(body) = self.dragon_body_id(id) else {
            return false;
        };
        let state = |g: &Self| g.dragon.get(id).map(|d| (d.position, d.health));
        let Some((at, old_health)) = state(self) else {
            return false;
        };
        let feet = [at.x, at.y, at.z];
        if self.dragon_stab_canceled(id as i32, feet) {
            return false;
        }
        let Some((hurt, magic)) =
            self.hurt_stabbed_dragon(id, body, base_damage, deals_damage, hand)
        else {
            return false;
        };
        if deals_knockback {
            let toward = self.extra_knockback_direction();
            self.stab_push_dragon(id, 0.4, toward);
            self.special_attack_slowdown(0.4);
            let strength = self.dragon_stab_knockback(id);
            if strength > 0.0 {
                self.stab_push_dragon(id, strength, toward);
                self.special_attack_slowdown(strength);
            }
        }
        if !hurt && !deals_knockback {
            return false;
        }
        // `EntityTypes.ENDER_DRAGON`: 16 wide and 8 high.
        if magic {
            self.critical_hit(self.lan_acting, id as i32, feet, 16.0, 8.0, true);
        }
        self.set_player_hurt_target(Some(id));
        self.dragon_stab_wear(id, hurt);
        let health = state(self).map_or(0.0, |(_, health)| health);
        self.damage_stats_and_hearts(old_health - health, feet, 8.0);
        true
    }

    /// Whether a native mod's `attack_entity` stops the stab on `entity`.
    fn dragon_stab_canceled(&mut self, entity: i32, at: [f64; 3]) -> bool {
        let mut canceled = false;
        self.native_attack_entity(self.dim.id(), entity, KIND, at, &mut canceled);
        canceled
    }

    /// The hurt of a stab on `part`: whether it landed, and whether
    /// enchantments added damage. None without a player.
    fn hurt_stabbed_dragon(
        &mut self,
        dragon: u32,
        part: u32,
        base_damage: f32,
        deals_damage: bool,
        hand: Hand,
    ) -> Option<(bool, bool)> {
        self.player.as_ref()?;
        let magic_boost = self.enchant_damage_bonus(KIND, Some(dragon));
        let (base_damage, magic_boost) = self.scaled_stab(base_damage, magic_boost, hand);
        let hurt = deals_damage
            && matches!(
                self.hit_special(
                    part,
                    base_damage + magic_boost,
                    true,
                    DamageKind::Spear,
                    None
                ),
                Hurt::Landed { .. }
            );
        Some((hurt, magic_boost > 0.0))
    }

    /// `getKnockback` of the weapon against the dragon.
    fn dragon_stab_knockback(&mut self, dragon: u32) -> f32 {
        let origin = self
            .dragon
            .get(dragon)
            .map(|d| [d.position.x, d.position.y, d.position.z]);
        self.extra_knockback(KIND, origin, 0.0).0
    }

    /// `itemAttackInteraction`, which hands the weapon a part's parent dragon,
    /// and the exhaustion.
    fn dragon_stab_wear(&mut self, dragon: u32, hurt: bool) {
        if let Some(stack) = self.held().cloned() {
            self.native_hurt_enemy(&stack, dragon, KIND);
            self.award_stat("used", &stack.item, 1);
            if hurt {
                self.post_attack_dragon_burst(dragon);
            }
            self.weapon_wear(&stack);
        }
        if !self.creative {
            self.special_attack_exhaustion();
        }
    }
}
