use std::f64::consts::{FRAC_PI_2, PI};

use super::engine::{TROOP_RADIUS, World};
use super::fighter::{Fighter, Input};

const BOT_SIGHT: f64 = 900.0;
const BOT_KEEP_AWAY: f64 = 300.0;
const BOT_LOOK_AHEAD: f64 = 60.0;
pub(super) const BOT_WANDER_TIME: f64 = 2.0;
/// A Crustacean raises Borrow Checker at this HP or less with an enemy in sight.
const SHIELD_HP: u8 = 60;
/// How far a troop with no enemy in sight walks to a power-up.
const POWER_UP_REACH: f64 = 400.0;

impl World {
    /// Fights the nearest Gopher in sight. With none in sight, it walks to a power-up nearby, or
    /// marches toward the nearest Gopher anywhere, and reports that the bot should steer around
    /// obstacles on its way. The Gophers are the link's mirrors.
    pub(super) fn decide(&self, bot: &Fighter) -> (Input, bool) {
        let nearest = self
            .peer
            .troops
            .values()
            .filter(|enemy| enemy.hp > 0)
            .map(|enemy| (enemy, (enemy.x - bot.x).hypot(enemy.y - bot.y)))
            .min_by(|a, b| a.1.total_cmp(&b.1));

        if let Some((enemy, distance)) = nearest
            && distance < BOT_SIGHT
        {
            let aim = (enemy.y - bot.y).atan2(enemy.x - bot.x);
            let move_angle = if distance < BOT_KEEP_AWAY { aim + FRAC_PI_2 } else { aim };
            let input = Input {
                fire: true,
                special: bot.hp <= SHIELD_HP,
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
        self.map.blocked(x, y, TROOP_RADIUS)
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
