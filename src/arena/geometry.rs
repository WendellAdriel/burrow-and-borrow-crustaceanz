use super::{Map, Obstacle, Rect};

/// The side of the squares that index obstacles, so a troop or a bullet only checks the obstacles
/// around it.
const GRID_CELL: f64 = 256.0;

impl Map {
    /// Lists, for every grid square, the obstacles that overlap it.
    pub(super) fn index(&mut self) {
        // The map is a few thousand units wide, so the casts cannot truncate.
        self.cols = (self.width / GRID_CELL).ceil() as usize;
        let rows = (self.height / GRID_CELL).ceil() as usize;
        let mut cells = vec![Vec::new(); self.cols * rows];
        for (index, obstacle) in self.obstacles.iter().enumerate() {
            let (left, top, right, bottom) = match *obstacle {
                Obstacle::Circle { x, y, r } => (x - r, y - r, x + r, y + r),
                Obstacle::Rect(Rect { x, y, w, h }) => (x, y, x + w, y + h),
            };
            self.each_cell(left, top, right, bottom, |cell| cells[cell].push(index));
        }
        self.cells = cells;
    }

    /// Calls `visit` for every grid square the box touches, clamped to the map.
    pub(super) fn each_cell(&self, left: f64, top: f64, right: f64, bottom: f64, mut visit: impl FnMut(usize)) {
        let rows = (self.height / GRID_CELL).ceil() as usize;
        // Clamped first, so the cast cannot overflow. NaN casts to 0.
        let clamp = |value: f64, count: usize| ((value / GRID_CELL).max(0.0) as usize).min(count.saturating_sub(1));
        for row in clamp(top, rows)..=clamp(bottom, rows) {
            for col in clamp(left, self.cols)..=clamp(right, self.cols) {
                visit(row * self.cols + col);
            }
        }
    }

    /// Calls `visit` for the obstacles around the box. An obstacle in several squares comes up once
    /// per square, which `push` and `trace` both tolerate.
    fn near(&self, left: f64, top: f64, right: f64, bottom: f64, mut visit: impl FnMut(&Obstacle)) {
        self.each_cell(left, top, right, bottom, |cell| {
            for &index in &self.cells[cell] {
                visit(&self.obstacles[index]);
            }
        });
    }

    /// Moves a circle at (`x`, `y`) out of every obstacle and back inside the arena.
    pub(super) fn push(&self, x: f64, y: f64, radius: f64) -> (f64, f64) {
        let (mut x, mut y) = (x, y);
        let (left, top, right, bottom) = (x - radius, y - radius, x + radius, y + radius);
        self.near(left, top, right, bottom, |obstacle| {
            (x, y) = push_out(obstacle, x, y, radius);
        });

        (
            x.clamp(radius, self.width - radius),
            y.clamp(radius, self.height - radius),
        )
    }

    /// The fraction of the segment from (`x`, `y`) along (`dx`, `dy`) where it first meets an
    /// obstacle or the arena's edge, or infinity when the whole segment is clear, with the unit
    /// normal of the surface it meets there.
    pub(super) fn trace(&self, x: f64, y: f64, dx: f64, dy: f64) -> (f64, f64, f64) {
        let mut hit = (f64::INFINITY, 0.0, 0.0);
        self.near(x.min(x + dx), y.min(y + dy), x.max(x + dx), y.max(y + dy), |obstacle| {
            let met = match *obstacle {
                Obstacle::Circle { x: cx, y: cy, r } => {
                    let t = segment_circle(x, y, dx, dy, cx, cy, r);
                    (t, (x + dx * t - cx) / r, (y + dy * t - cy) / r)
                }
                Obstacle::Rect(ref rect) => segment_rect(x, y, dx, dy, rect),
            };
            if met.0 < hit.0 {
                hit = met;
            }
        });
        let edge = segment_leaves(x, y, dx, dy, self.width, self.height);
        if edge.0 <= 1.0 && edge.0 < hit.0 {
            hit = edge;
        }

        hit
    }

    /// Whether a circle at (`x`, `y`) overlaps an obstacle or the arena's edge.
    pub(super) fn blocked(&self, x: f64, y: f64, radius: f64) -> bool {
        self.push(x, y, radius) != (x, y)
    }
}

/// Moves a circle at (`x`, `y`) out of one obstacle.
fn push_out(obstacle: &Obstacle, x: f64, y: f64, radius: f64) -> (f64, f64) {
    match *obstacle {
        Obstacle::Circle { x: cx, y: cy, r } => {
            let (mut dx, dy) = (x - cx, y - cy);
            let mut distance = dx.hypot(dy);
            let gap = r + radius;
            if distance >= gap {
                return (x, y);
            }
            if distance == 0.0 {
                (dx, distance) = (1.0, 1.0);
            }

            (cx + dx / distance * gap, cy + dy / distance * gap)
        }
        Obstacle::Rect(Rect { x: left, y: top, w, h }) => {
            let (cx, cy) = (x.clamp(left, left + w), y.clamp(top, top + h));
            let (dx, dy) = (x - cx, y - cy);
            let distance = dx.hypot(dy);
            if distance >= radius {
                return (x, y);
            }
            if distance > 0.0 {
                return (cx + dx / distance * radius, cy + dy / distance * radius);
            }

            // The center is inside the rectangle: leave by the nearest side.
            let sides = [x - left, left + w - x, y - top, top + h - y];
            let nearest = sides.into_iter().fold(f64::INFINITY, f64::min);
            if nearest == sides[0] {
                (left - radius, y)
            } else if nearest == sides[1] {
                (left + w + radius, y)
            } else if nearest == sides[2] {
                (x, top - radius)
            } else {
                (x, top + h + radius)
            }
        }
    }
}

/// The fraction t in 0..=1 where the segment first touches the circle, or infinity.
pub(super) fn segment_circle(x: f64, y: f64, dx: f64, dy: f64, cx: f64, cy: f64, r: f64) -> f64 {
    let (fx, fy) = (x - cx, y - cy);
    if fx * fx + fy * fy <= r * r {
        return 0.0;
    }
    let a = dx * dx + dy * dy;
    if a == 0.0 {
        return f64::INFINITY;
    }
    let b = 2.0 * (fx * dx + fy * dy);
    let c = fx * fx + fy * fy - r * r;
    let discriminant = b * b - 4.0 * a * c;
    if discriminant < 0.0 {
        return f64::INFINITY;
    }
    let t = (-b - discriminant.sqrt()) / (2.0 * a);
    if (0.0..=1.0).contains(&t) { t } else { f64::INFINITY }
}

/// The normal of the side an axis-aligned move along `delta` meets: x for axis 0, y for axis 1.
fn facing(axis: usize, delta: f64) -> (f64, f64) {
    let n = -1.0_f64.copysign(delta);
    if axis == 0 { (n, 0.0) } else { (0.0, n) }
}

/// The fraction t in 0..=1 where the segment first enters the rectangle, or infinity, with the
/// normal of the side it enters by.
fn segment_rect(x: f64, y: f64, dx: f64, dy: f64, rect: &Rect) -> (f64, f64, f64) {
    let (mut enter, mut exit, mut normal) = (0.0_f64, 1.0_f64, (0.0, 0.0));
    let axes = [(x, dx, rect.x, rect.x + rect.w), (y, dy, rect.y, rect.y + rect.h)];
    for (axis, (from, delta, low, high)) in axes.into_iter().enumerate() {
        if delta == 0.0 {
            if from < low || from > high {
                return (f64::INFINITY, 0.0, 0.0);
            }
            continue;
        }
        let (t1, t2) = ((low - from) / delta, (high - from) / delta);
        if t1.min(t2) > enter {
            enter = t1.min(t2);
            normal = facing(axis, delta);
        }
        exit = exit.min(t1.max(t2));
        if enter > exit {
            return (f64::INFINITY, 0.0, 0.0);
        }
    }

    (enter, normal.0, normal.1)
}

/// The fraction t where the segment leaves the arena, or infinity if it stays in, with the inward
/// normal of the edge it crosses.
fn segment_leaves(x: f64, y: f64, dx: f64, dy: f64, width: f64, height: f64) -> (f64, f64, f64) {
    let mut hit = (f64::INFINITY, 0.0, 0.0);
    for (axis, (from, delta, size)) in [(x, dx, width), (y, dy, height)].into_iter().enumerate() {
        let at = if delta < 0.0 {
            -from / delta
        } else if delta > 0.0 {
            (size - from) / delta
        } else {
            f64::INFINITY
        };
        if at < hit.0 {
            let (nx, ny) = facing(axis, delta);
            hit = (at, nx, ny);
        }
    }

    hit
}
