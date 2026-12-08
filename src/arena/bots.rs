use std::f64::consts::{FRAC_PI_2, PI};

use super::classes::{CLASS_MEDIC, Class, HAZE_SIGHT, STORM_EVERY, STORM_FOR, class_of};
use super::engine::World;
use super::fighter::{Fighter, Input};

const BOT_LOOK_AHEAD: f64 = 60.0;
pub(super) const BOT_WANDER_TIME: f64 = 2.0;
/// A Crustacean raises Borrow Checker at this share of its class's HP or less, with an enemy in
/// sight.
const SHIELD_SHARE: f64 = 0.6;
/// How far a troop with no enemy in sight walks to a power-up.
const POWER_UP_REACH: f64 = 400.0;
/// How close a Medic walks to the hurt ally it follows, well inside the heal range.
const MEDIC_FOLLOW: f64 = 80.0;

impl World {
    /// Fights the nearest Gopher in its class's sight. With none in sight, it walks to a power-up
    /// nearby, or marches toward the nearest Gopher anywhere, and reports that the bot should steer
    /// around obstacles on its way. A Medic walks to the nearest hurt ally in sight instead, still
    /// shooting. The Gophers are the link's mirrors.
    pub(super) fn decide(&self, bot: &Fighter) -> (Input, bool) {
        let (mut input, wander) = self.fight(bot);
        if bot.class != CLASS_MEDIC {
            return (input, wander);
        }
        let Some(heading) = self.nearest_hurt_ally(bot) else {
            return (input, wander);
        };
        input.move_angle = heading;
        input.move_power = 255;
        if !input.fire {
            input.aim_angle = heading;
        }

        (input, false)
    }

    fn fight(&self, bot: &Fighter) -> (Input, bool) {
        let class = class_of(bot.class);
        let nearest = self
            .peer
            .troops
            .values()
            .filter(|enemy| enemy.hp > 0)
            .map(|enemy| (enemy, (enemy.x - bot.x).hypot(enemy.y - bot.y)))
            .min_by(|a, b| a.1.total_cmp(&b.1));

        if let Some((enemy, distance)) = nearest
            && distance < self.sight(&class)
        {
            let aim = (enemy.y - bot.y).atan2(enemy.x - bot.x);
            let move_angle = if distance < class.keep_away {
                aim + FRAC_PI_2
            } else {
                aim
            };
            let input = Input {
                fire: true,
                special: f64::from(bot.hp) <= f64::from(class.hp) * SHIELD_SHARE,
                move_angle,
                move_power: 255,
                aim_angle: aim,
            };
            return (input, false);
        }
        if let Some(heading) = self.nearest_power_up(bot) {
            return (march(heading), true);
        }
        if let Some((enemy, _)) = nearest {
            return (march((enemy.y - bot.y).atan2(enemy.x - bot.x)), true);
        }

        // Nobody to fight: drift toward the other side's half.
        (march(PI), true)
    }

    /// How far a bot of the class sees enemies and allies, halved in fog and sandstorms.
    fn sight(&self, class: &Class) -> f64 {
        if self.map.fog || self.sandstorm() {
            class.sight * HAZE_SIGHT
        } else {
            class.sight
        }
    }

    /// Whether the desert's sandstorm blows now, by the wall clock.
    pub(super) fn sandstorm(&self) -> bool {
        self.map.sandstorm && self.battle_seconds().rem_euclid(STORM_EVERY) < STORM_FOR
    }

    /// Heads for the closest ally in sight short of its HP, unless already within `MEDIC_FOLLOW`.
    fn nearest_hurt_ally(&self, bot: &Fighter) -> Option<f64> {
        let sight = self.sight(&class_of(bot.class));
        self.troops
            .values()
            .filter(|ally| ally.id != bot.id && ally.alive && ally.hp < class_of(ally.class).hp)
            .map(|ally| (ally, (ally.x - bot.x).hypot(ally.y - bot.y)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|&(_, distance)| distance < sight && distance > MEDIC_FOLLOW)
            .map(|(ally, _)| (ally.y - bot.y).atan2(ally.x - bot.x))
    }

    /// Heads for the closest waiting power-up within `POWER_UP_REACH`, on either half.
    fn nearest_power_up(&self, bot: &Fighter) -> Option<f64> {
        self.power_ups
            .iter()
            .chain(&self.peer.power_ups)
            .filter(|spot| spot.waiting)
            .map(|spot| (spot, (spot.x - bot.x).hypot(spot.y - bot.y)))
            .filter(|&(_, distance)| distance < POWER_UP_REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(spot, _)| (spot.y - bot.y).atan2(spot.x - bot.x))
    }

    /// Whether walking along `heading` runs the bot into an obstacle just ahead.
    pub(super) fn blocked_ahead(&self, bot: &Fighter, heading: f64) -> bool {
        let (x, y) = (
            bot.x + heading.cos() * BOT_LOOK_AHEAD,
            bot.y + heading.sin() * BOT_LOOK_AHEAD,
        );
        self.map.blocked(x, y, class_of(bot.class).radius)
    }

    /// Turns toward a direction near `want` with no obstacle just ahead.
    pub(super) fn free_heading(&self, bot: &Fighter, want: f64) -> f64 {
        for i in 1..=8 {
            let candidate = want + (fastrand::f64() - 0.5) * PI * f64::from(i) / 4.0;
            if !self.blocked_ahead(bot, candidate) {
                return candidate;
            }
        }

        want + PI
    }
}

fn march(heading: f64) -> Input {
    Input {
        move_angle: heading,
        move_power: 255,
        aim_angle: heading,
        ..Input::default()
    }
}
