//! What Crustaceanz counts in the running battle. The world's lock guards it.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use super::classes::{PerClass, class_of};
use super::engine::World;
use super::fighter::Fighter;
use super::{Ace, Faction, Meter, Runtime, Totals, Veteran};

const HOUR: i64 = 3600;

/// The wall clock that decides the hourly battles, in Unix seconds. Tests move it by hand.
#[derive(Clone)]
pub struct Clock(Arc<dyn Fn() -> f64 + Send + Sync>);

impl Clock {
    pub fn new(now: impl Fn() -> f64 + Send + Sync + 'static) -> Self {
        Self(Arc::new(now))
    }

    pub fn system() -> Self {
        Self::new(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0.0, |elapsed| elapsed.as_secs_f64())
        })
    }

    pub(super) fn now(&self) -> f64 {
        (self.0)()
    }

    /// The battle that should be running now: the start of the current UTC hour.
    pub(super) fn hour(&self) -> i64 {
        // Unix seconds fit an i64 for billions of years, so the cast cannot truncate.
        let seconds = self.now().floor() as i64;
        seconds - seconds.rem_euclid(HOUR)
    }
}

impl fmt::Debug for Clock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Clock")
    }
}

#[derive(Debug)]
pub(super) struct Tally {
    tag: String,
    class: u8,
    kills: u32,
}

#[derive(Debug, Default)]
pub(super) struct Running {
    /// The battle's start in Unix seconds, always on the hour.
    pub(super) id: i64,
    pub(super) totals: Totals,
    lifespan_sum: f64,
    pub(super) ace: Option<Ace>,
    pub(super) class_aces: PerClass<Option<Ace>>,
    pub(super) veteran: Option<Veteran>,
    /// The base troops fielded, which picks each one's class from `BASE_ROTATION`.
    pub(super) based: usize,
    /// The latest airdrop landed, `None` before the first.
    pub(super) dropped: Option<usize>,
    /// The kills of every troop fielded in this battle, kept after it dies, since its last bullets
    /// can still kill. A shooter missing here fought in an earlier battle.
    pub(super) tallies: HashMap<u32, Tally>,

    pub(super) runtime: Runtime,
    cpu_sum: f64,
    step_sum: f64,
    samples: u32,
    pub(super) rtt_sum: f64,
    pub(super) rtt_samples: u32,

    /// The heroes marked in frames, from the latest measure of both sides.
    pub(super) ace_id: u32,
    pub(super) veteran_id: u32,
}

impl Running {
    pub(super) fn new(id: i64) -> Self {
        Self { id, ..Self::default() }
    }

    pub(super) fn fielded(&mut self, troop: &Fighter) {
        self.tallies.insert(
            troop.id,
            Tally {
                tag: troop.tag(),
                class: troop.class,
                kills: 0,
            },
        );
        self.totals.fielded += 1;
        self.totals.classes.at(troop.class).fielded += 1;
        if troop.reinforcement {
            self.totals.reinforcements += 1;
        }
    }

    /// Adds one meter reading to the battle's runtime peaks and averages.
    pub(super) fn sample(&mut self, meter: &Meter) {
        let runtime = &mut self.runtime;
        runtime.runtime.clone_from(&meter.runtime);
        runtime.peak_rss_bytes = runtime.peak_rss_bytes.max(meter.rss_bytes);
        runtime.peak_cpu_percent = runtime.peak_cpu_percent.max(meter.cpu_percent);
        runtime.peak_step_micros = runtime.peak_step_micros.max(meter.step_micros);
        runtime.peak_tasks = runtime.peak_tasks.max(meter.tasks);
        runtime.peak_troops = runtime.peak_troops.max(meter.troops);
        self.samples += 1;
        self.cpu_sum += meter.cpu_percent;
        self.step_sum += meter.step_micros;
        runtime.average_cpu_percent = self.cpu_sum / f64::from(self.samples);
        runtime.average_step_micros = self.step_sum / f64::from(self.samples);
    }

    pub(super) fn started_at(&self) -> String {
        rfc3339(self.id)
    }

    pub(super) fn ends_at(&self) -> String {
        rfc3339(self.id + HOUR)
    }
}

impl World {
    /// How long the battle has run by the wall clock, so both servers agree on it.
    pub(super) fn battle_seconds(&self) -> f64 {
        // Battle IDs are hours in Unix seconds, well inside f64's exact integers.
        self.clock.now() - self.battle.id as f64
    }

    /// Counts one of our troops killed by a Gopher: a death for us, a kill for them.
    pub(super) fn died(&mut self, id: u32) {
        let Some(troop) = self.troops.get(&id) else {
            return;
        };
        let life = self.now - troop.born_at;
        let totals = &mut self.battle.totals;
        totals.deaths += 1;
        totals.classes.at(troop.class).deaths += 1;
        self.battle.lifespan_sum += life;
        totals.average_lifespan_seconds = self.battle.lifespan_sum / f64::from(totals.deaths);
        self.check_veteran(id);
    }

    /// Counts a kill by one of our troops, as the peer reported it. Kills by troops of an earlier
    /// battle are ignored.
    pub(super) fn scored(&mut self, shooter: u32) {
        let at = self.battle_seconds();
        let battle = &mut self.battle;
        let Some(tally) = battle.tallies.get_mut(&shooter) else {
            return;
        };
        battle.totals.kills += 1;
        battle.totals.classes.at(tally.class).kills += 1;
        tally.kills += 1;
        let ace = Ace {
            id: shooter,
            tag: tally.tag.clone(),
            faction: Faction::Crustaceanz,
            class: class_of(tally.class).name.to_owned(),
            kills: tally.kills,
            at,
        };
        let best = battle.class_aces.at(tally.class);
        if best.as_ref().is_none_or(|best| tally.kills > best.kills) {
            *best = Some(ace.clone());
        }
        if battle.ace.as_ref().is_none_or(|best| tally.kills > best.kills) {
            battle.ace = Some(ace);
        }
    }

    /// Makes the troop the Veteran when it has stayed alive the longest so far.
    pub(super) fn check_veteran(&mut self, id: u32) {
        let Some(troop) = self.troops.get(&id) else {
            return;
        };
        let life = self.now - troop.born_at;
        if self
            .battle
            .veteran
            .as_ref()
            .is_none_or(|veteran| life > veteran.seconds)
        {
            self.battle.veteran = Some(Veteran {
                id,
                tag: troop.tag(),
                faction: Faction::Crustaceanz,
                seconds: life,
            });
        }
    }

    /// Checks every living troop for the Veteran.
    pub(super) fn check_veterans(&mut self) {
        let living: Vec<u32> = self
            .troops
            .values()
            .filter(|troop| troop.alive)
            .map(|troop| troop.id)
            .collect();
        for id in living {
            self.check_veteran(id);
        }
    }
}

/// Unix seconds as an RFC 3339 UTC time, such as "2026-12-07T16:00:00Z".
fn rfc3339(seconds: i64) -> String {
    let (days, time) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Howard Hinnant's days-to-civil conversion.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);

    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        time / 3600,
        time % 3600 / 60,
        time % 60
    )
}

#[cfg(test)]
mod tests {
    use super::rfc3339;

    #[test]
    fn battle_hours_read_as_utc_times() {
        assert_eq!(rfc3339(1_796_659_200), "2026-12-07T16:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
    }
}
