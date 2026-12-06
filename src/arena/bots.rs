use std::f64::consts::{FRAC_PI_2, PI};

use super::Input;
use super::engine::{PLAYER_RADIUS, World, faction_of};
use super::fighter::Fighter;

const BOT_SIGHT: f64 = 900.0;
const BOT_KEEP_AWAY: f64 = 300.0;
const BOT_LOOK_AHEAD: f64 = 60.0;
pub(super) const BOT_WANDER_TIME: f64 = 2.0;

impl World {
    /// Aims at the nearest enemy in sight, or reports that the bot should wander. Bots use no
    /// specials or power-ups.
    pub(super) fn decide(&self, bot: &Fighter, heading: f64) -> (Input, bool) {
        let target = self
            .players
            .values()
            .filter(|other| other.alive && faction_of(other.id) != faction_of(bot.id))
            .map(|other| (other, (other.x - bot.x).hypot(other.y - bot.y)))
            .filter(|&(_, distance)| distance < BOT_SIGHT)
            .min_by(|a, b| a.1.total_cmp(&b.1));

        let Some((target, distance)) = target else {
            return (
                Input {
                    move_angle: heading,
                    move_power: 255,
                    aim_angle: heading,
                    ..Input::default()
                },
                true,
            );
        };

        let aim = (target.y - bot.y).atan2(target.x - bot.x);
        let move_angle = if distance < BOT_KEEP_AWAY { aim + FRAC_PI_2 } else { aim };

        (
            Input {
                fire: true,
                special: false,
                move_angle,
                move_power: 255,
                aim_angle: aim,
            },
            false,
        )
    }

    /// Whether walking along `heading` runs the bot into an obstacle just ahead.
    pub(super) fn blocked_ahead(&self, bot: &Fighter, heading: f64) -> bool {
        let (x, y) = (
            bot.x + heading.cos() * BOT_LOOK_AHEAD,
            bot.y + heading.sin() * BOT_LOOK_AHEAD,
        );
        self.map.blocked(x, y, PLAYER_RADIUS)
    }

    /// Turns the bot toward a direction with no obstacle just ahead.
    pub(super) fn free_heading(&self, bot: &Fighter, mut heading: f64) -> f64 {
        for _ in 0..8 {
            let candidate = heading + (fastrand::f64() - 0.5) * PI;
            if !self.blocked_ahead(bot, candidate) {
                return candidate;
            }
            heading += FRAC_PI_2;
        }

        heading
    }
}
