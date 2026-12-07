//! What one viewer sees: the troops, bullets and power-ups in their view, and the minimap.

use super::engine::{World, power_up_wire};
use super::{Bullet, Dot, FRAME_LINK_UP, Frame, PowerUp, Troop};

/// Widens a view so troops walking in are already there.
const VIEW_MARGIN: f64 = 200.0;
pub(super) const MAX_VIEW_W: f64 = 4000.0;
pub(super) const MAX_VIEW_H: f64 = 2500.0;
pub(super) const START_VIEW_W: f64 = 1600.0;
pub(super) const START_VIEW_H: f64 = 900.0;

/// The part of the map a viewer sees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl World {
    /// The view a new viewer starts with: the middle of the map.
    pub(super) fn start_view(&self) -> View {
        View {
            x: self.map.width / 2.0 - START_VIEW_W / 2.0,
            y: self.map.height / 2.0 - START_VIEW_H / 2.0,
            w: START_VIEW_W,
            h: START_VIEW_H,
        }
    }

    /// The frame for `view`, plus `VIEW_MARGIN`: troops and bullets nearest the view's center
    /// first, so the encoder's caps drop the edges.
    pub(super) fn view(&self, view: View) -> Frame {
        let (w, h) = (view.w.clamp(0.0, MAX_VIEW_W), view.h.clamp(0.0, MAX_VIEW_H));
        let (cx, cy) = (view.x + view.w / 2.0, view.y + view.h / 2.0);
        let (left, right) = (cx - w / 2.0 - VIEW_MARGIN, cx + w / 2.0 + VIEW_MARGIN);
        let (top, bottom) = (cy - h / 2.0 - VIEW_MARGIN, cy + h / 2.0 + VIEW_MARGIN);
        let inside = |x: f64, y: f64| x >= left && x <= right && y >= top && y <= bottom;
        let distance = |x: f64, y: f64| (x - cx).hypot(y - cy);

        let mut troops: Vec<Troop> = self
            .troops
            .values()
            .filter(|troop| troop.alive && inside(troop.x, troop.y))
            .map(|troop| troop.record(self.now))
            .chain(
                self.peer
                    .troops
                    .values()
                    .filter(|mirror| mirror.hp > 0 && inside(mirror.x, mirror.y))
                    .cloned(),
            )
            .collect();
        troops.sort_by(|a, b| distance(a.x, a.y).total_cmp(&distance(b.x, b.y)));

        let mut bullets: Vec<Bullet> = self
            .bullets
            .list
            .iter()
            .filter(|shot| inside(shot.x, shot.y))
            .map(|shot| Bullet {
                x: shot.x,
                y: shot.y,
                angle: shot.angle,
                faction: shot.faction,
            })
            .collect();
        bullets.sort_by(|a, b| distance(a.x, a.y).total_cmp(&distance(b.x, b.y)));

        let power_ups = self
            .power_ups
            .iter()
            .chain(&self.peer.power_ups)
            .filter(|spot| spot.waiting && inside(spot.x, spot.y))
            .map(|spot| PowerUp {
                id: spot.id,
                kind: power_up_wire(spot.kind),
                x: spot.x,
                y: spot.y,
            })
            .collect();

        Frame {
            tick: self.tick,
            flags: if self.linked() { FRAME_LINK_UP } else { 0 },
            ace: self.battle.ace_id,
            veteran: self.battle.veteran_id,
            troops,
            bullets,
            power_ups,
        }
    }

    /// Every living troop on both sides, for the minimap.
    pub(super) fn dots(&self) -> Vec<Dot> {
        let ours = self.troops.values().filter(|troop| troop.alive).map(|troop| Dot {
            x: troop.x,
            y: troop.y,
            faction: 1,
        });
        let theirs = self
            .peer
            .troops
            .values()
            .filter(|mirror| mirror.hp > 0)
            .map(|mirror| Dot {
                x: mirror.x,
                y: mirror.y,
                faction: 0,
            });

        ours.chain(theirs).collect()
    }
}
