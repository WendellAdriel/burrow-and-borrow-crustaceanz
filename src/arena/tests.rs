//! Engine tests. Expected numbers come from the war rules: radius 20, speed 260/s, bullets 900/s for
//! 900 units, 20 damage, a shot every 250 ms (125 ms with Rapid Fire), a 15 s special cooldown, a
//! 1.25 s shield, and no respawns. Spots come from protocol/maps/forest.json, the same ones the Gopherz tests
//! use: the lane along y 200 from x 500 to 1600 is clear, and the log at x 1802, y 3857 has open
//! ground to its left.

use std::f64::consts::{FRAC_PI_2, PI};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use super::airdrop::{AIRDROP_CRUSTACEANZ, AIRDROP_GOPHERZ};
use super::battle::Clock;
use super::classes::{CLASS_GRUNT, CLASS_HEAVY, CLASS_MEDIC, CLASS_SCOUT, CLASS_SNIPER, MAX_RADIUS, class_of};
use super::engine::{NotAdded, SPAWN_PROTECTION, Shot, Sides, TICK_RATE, World, active, apply};
use super::fighter::Input;
use super::game::Budget;
use super::view::View;
use super::{
    ARENAS, Ace, CRUSTACEAN_BIT, Event, FLAG_DAMAGE, FLAG_OVERSHIELD, FLAG_PROTECTED, FLAG_RAPID, FLAG_REINFORCEMENT,
    FLAG_RICOCHET, FLAG_SHIELD, Faction, LeadCount, LinkStats, LinkTick, Map, Meter, PerClass, PowerUpKind, Runtime,
    Totals, Troop, Veteran, Zone, ZoneKind,
};

/// A Gopher: its ID has no Crustacean bit.
const ENEMY: u32 = 7;
const LANE: (f64, f64) = (500.0, 200.0);
/// 160 units left of the log at x 1802; a troop against it stops at x 1782.
const WALL_START: (f64, f64) = (1642.0, 3887.0);
/// 2026-12-07 14:30 UTC, half an hour into a battle in the forest. On that day 14:00 is the forest,
/// 15:00 the desert, 16:00 the snow and 17:00 the swamp.
const HALF_PAST: f64 = 1_796_653_800.0;

/// A grunt's HP and radius.
const MAX_HP: u8 = 100;
const TROOP_RADIUS: f64 = 20.0;

type Hand = Arc<Mutex<f64>>;

fn world(base: usize) -> World {
    world_at(base, HALF_PAST).0
}

/// A world whose wall clock the test moves by hand.
fn world_at(base: usize, at: f64) -> (World, Hand) {
    let hand = Arc::new(Mutex::new(at));
    let read = Arc::clone(&hand);
    let clock = Clock::new(move || *read.lock().unwrap_or_else(PoisonError::into_inner));
    let world = World::new(Map::load("forest").unwrap(), Sides { base, max: 5 }, clock);

    (world, hand)
}

#[test]
fn every_arena_leaves_spawns_power_ups_and_airdrops_clear() {
    for arena in ARENAS {
        let map = Map::load(arena).unwrap();
        for zone in [&map.spawns.gopherz, &map.spawns.crustaceanz] {
            for i in 0..400_u32 {
                let x = zone.x + TROOP_RADIUS + f64::from(i % 20) * (zone.w - 2.0 * TROOP_RADIUS) / 19.0;
                let y = zone.y + TROOP_RADIUS + f64::from(i / 20) * (zone.h - 2.0 * TROOP_RADIUS) / 19.0;
                assert!(
                    !map.blocked(x, y, TROOP_RADIUS),
                    "{arena}: spawn {zone:?} blocked at ({x}, {y})"
                );
            }
        }
        for spot in &map.power_ups {
            let twin = &map.power_ups[usize::from(spot.id ^ 1)];
            assert!(
                !map.blocked(spot.x, spot.y, TROOP_RADIUS),
                "{arena}: {spot:?} is blocked"
            );
            assert!(
                twin.x == map.width - spot.x && twin.y == spot.y && twin.kind == spot.kind,
                "{arena}: {spot:?}"
            );
        }
        for drop in &map.airdrops {
            assert!(
                !map.blocked(drop.x, drop.y, TROOP_RADIUS),
                "{arena}: {drop:?} is blocked"
            );
        }
    }
}

fn tick_clock(hand: &Hand, seconds: f64) {
    *hand.lock().unwrap() += seconds;
}

/// Adds a Crustacean with no task and no spawn protection, so only the test sets its input.
fn place(world: &mut World, x: f64, y: f64) -> u32 {
    place_as(world, CLASS_GRUNT, x, y)
}

fn steer(world: &World, id: u32, input: Input) {
    world.troops[&id].controls.set(input);
}

/// Steps the world at the real tick rate for the given number of seconds.
fn run(world: &mut World, seconds: f64) {
    let dt = 1.0 / f64::from(TICK_RATE);
    for _ in 0..(seconds * f64::from(TICK_RATE)).round() as usize {
        world.advance(dt);
    }
}

/// Fires a Gopher bullet at the troop from 100 units to its right.
fn shoot(world: &mut World, id: u32) {
    let (x, y) = (world.troops[&id].x, world.troops[&id].y);
    world.bullets.next_id += 1;
    world.bullets.list.push(Shot {
        id: world.bullets.next_id,
        shooter: ENEMY,
        faction: 0,
        class: CLASS_GRUNT,
        x: x + 100.0,
        y,
        angle: PI,
        flags: 0,
        traveled: 0.0,
        bounced: false,
        blocked: Vec::new(),
    });
}

fn walk(angle: f64) -> Input {
    Input {
        move_angle: angle,
        move_power: 255,
        ..Input::default()
    }
}

fn fire() -> Input {
    Input {
        fire: true,
        ..Input::default()
    }
}

fn gopher(id: u32, x: f64, y: f64, hp: u8) -> Troop {
    Troop {
        id,
        x,
        y,
        angle: 0.0,
        hp,
        flags: 0,
        adjective: 0,
        noun: 0,
        class: 0,
    }
}

fn near(got: f64, want: f64) -> bool {
    (got - want).abs() < 1e-6
}

fn sent(world: &World, wanted: fn(&Event) -> bool) -> Vec<Event> {
    world
        .peer
        .outbox
        .iter()
        .filter(|event| wanted(event))
        .cloned()
        .collect()
}

#[test]
fn troops_walk_at_their_speed_and_stop_at_walls_and_edges() {
    let mut world = world(0);
    let walker = place(&mut world, LANE.0, LANE.1);
    let edge = place(&mut world, 100.0, 200.0);
    let wall = place(&mut world, WALL_START.0, WALL_START.1);
    steer(&world, walker, walk(0.0));
    steer(&world, edge, walk(PI));
    steer(&world, wall, walk(0.0));

    run(&mut world, 1.0);

    let walker = &world.troops[&walker];
    assert!(
        near(walker.x, 760.0) && near(walker.y, 200.0),
        "walker at ({}, {})",
        walker.x,
        walker.y
    );
    assert!(
        near(world.troops[&edge].x, 20.0),
        "edge walker at x {}",
        world.troops[&edge].x
    );
    assert!(
        near(world.troops[&wall].x, 1782.0),
        "wall walker at x {}",
        world.troops[&wall].x
    );
}

#[test]
fn speed_makes_troops_forty_percent_faster() {
    let mut world = world(0);
    let id = place(&mut world, LANE.0, LANE.1);
    world.troops.get_mut(&id).unwrap().speed_until = 100.0;
    steer(&world, id, walk(0.0));

    run(&mut world, 1.0);

    assert!(near(world.troops[&id].x, 864.0), "x {}", world.troops[&id].x);
}

#[test]
fn a_long_step_cannot_carry_a_troop_through_a_wall() {
    let mut world = world(0);
    let id = place(&mut world, 1780.0, WALL_START.1);
    world.troops.get_mut(&id).unwrap().speed_until = 100.0;
    steer(&world, id, walk(0.0));

    world.advance(0.25);

    assert!(world.troops[&id].x <= 1782.0, "x {}", world.troops[&id].x);
}

#[test]
fn bullets_stop_at_obstacles_and_expire_at_their_range() {
    let mut world = world(0);
    let walled = place(&mut world, 1722.0, WALL_START.1);
    let in_lane = place(&mut world, LANE.0, LANE.1);
    steer(&world, walled, fire());
    steer(&world, in_lane, fire());
    run(&mut world, 0.05);
    steer(&world, walled, Input::default());
    steer(&world, in_lane, Input::default());
    assert_eq!(world.bullets.list.len(), 2);

    run(&mut world, 0.05);
    assert_eq!(world.bullets.list.len(), 1, "the log should stop one bullet");
    assert_eq!(world.bullets.list[0].shooter, in_lane);

    run(&mut world, 0.85);
    assert_eq!(
        world.bullets.list.len(),
        1,
        "the bullet expired before flying 900 units"
    );
    run(&mut world, 0.05);
    assert!(world.bullets.list.is_empty(), "a bullet still flies after 900 units");
}

#[test]
fn a_faction_never_hits_itself() {
    let mut world = world(0);
    let shooter = place(&mut world, LANE.0, LANE.1);
    let teammate = place(&mut world, LANE.0 + 200.0, LANE.1);
    steer(&world, shooter, fire());

    run(&mut world, 0.5);

    assert_eq!(world.troops[&teammate].hp, MAX_HP);
}

#[test]
fn fire_rate_is_enforced_and_shots_counted() {
    for (rapid, shots) in [(false, 4), (true, 8)] {
        let mut world = world(0);
        let id = place(&mut world, LANE.0, LANE.1);
        if rapid {
            world.troops.get_mut(&id).unwrap().rapid_until = 100.0;
        }
        steer(&world, id, fire());

        run(&mut world, 1.0);

        assert_eq!(world.battle.totals.shots, shots, "rapid fire {rapid}");
    }
}

#[test]
fn borrow_checker_shields_for_a_second_and_a_quarter_every_fifteen() {
    let mut world = world(0);
    let id = place(&mut world, LANE.0, LANE.1);
    steer(
        &world,
        id,
        Input {
            special: true,
            ..Input::default()
        },
    );

    run(&mut world, 0.05);
    assert_eq!(world.battle.totals.specials, 1);
    assert_ne!(world.troops[&id].flags(world.now) & FLAG_SHIELD, 0);
    run(&mut world, 1.15);
    assert_ne!(
        world.troops[&id].flags(world.now) & FLAG_SHIELD,
        0,
        "the shield dropped before 1.25 s"
    );
    run(&mut world, 0.1);
    assert_eq!(
        world.troops[&id].flags(world.now) & FLAG_SHIELD,
        0,
        "the shield lasted past 1.25 s"
    );

    run(&mut world, 13.7);
    assert_eq!(world.battle.totals.specials, 1, "a special before the cooldown ended");
    run(&mut world, 0.05);
    assert_eq!(world.battle.totals.specials, 2);
}

#[test]
fn each_shielded_troop_blocks_a_bullet_once() {
    let mut world = world(0);
    let front = place(&mut world, LANE.0, LANE.1);
    let back = place(&mut world, LANE.0 - 60.0, LANE.1);
    for id in [front, back] {
        world.troops.get_mut(&id).unwrap().shield_until = 100.0;
    }

    shoot(&mut world, front);
    run(&mut world, 0.3);

    assert_eq!((world.troops[&front].hp, world.troops[&back].hp), (MAX_HP, MAX_HP));
    assert_eq!(world.battle.totals.special_effect, 2, "one block per shielded troop");
}

#[test]
fn power_ups_last_eight_seconds_and_come_back_after_twenty() {
    let mut world = world(0);
    let (x, y) = (world.power_ups[0].x, world.power_ups[0].y);
    let id = place(&mut world, x, y);

    run(&mut world, 0.05);
    let speed = |world: &World| active(world.now, world.troops[&id].speed_until);
    assert!(speed(&world) && !world.power_ups[0].waiting && world.battle.totals.power_ups == 1);
    let troop = world.troops.get_mut(&id).unwrap();
    (troop.x, troop.y) = LANE;

    run(&mut world, 7.9);
    assert!(speed(&world), "speed wore off before 8 s");
    run(&mut world, 0.1);
    assert!(!speed(&world), "speed lasted past 8 s");

    run(&mut world, 11.9);
    assert!(!world.power_ups[0].waiting, "the power-up came back before 20 s");
    run(&mut world, 0.1);
    assert!(world.power_ups[0].waiting, "the power-up didn't come back after 20 s");
}

#[test]
fn only_odd_power_ups_on_the_crab_half_belong_to_crustaceanz() {
    let world = world(0);

    let (crate_, spots) = world.power_ups.split_last().unwrap();
    assert_eq!((spots.len(), crate_.id), (12, AIRDROP_CRUSTACEANZ));
    for spot in spots {
        assert!(
            spot.id % 2 == 1 && spot.x >= world.map.width / 2.0,
            "power-up {}",
            spot.id
        );
    }
}

#[test]
fn the_dead_never_come_back() {
    let mut world = world(0);
    let id = place(&mut world, LANE.0, LANE.1);
    world.open(1);

    run(&mut world, 2.0);
    for _ in 0..5 {
        shoot(&mut world, id);
        run(&mut world, 0.15);
    }

    assert!(
        !world.troops.get(&id).is_some_and(|troop| troop.alive),
        "alive after five hits"
    );
    let kills = sent(&world, |event| matches!(event, Event::Kill { .. }));
    assert!(
        matches!(kills.as_slice(), [Event::Kill { bullet_id, shooter_id: ENEMY, victim_id }] if *bullet_id != 0 && *victim_id == id),
        "kills {kills:?}"
    );
    let totals = &world.battle.totals;
    assert!(
        totals.deaths == 1 && near(totals.average_lifespan_seconds, 2.7),
        "{totals:?}"
    );

    run(&mut world, 10.0);
    assert!(!world.troops.contains_key(&id) && world.alive() == 0);
}

#[test]
fn protected_troops_let_bullets_pass() {
    let mut world = world(0);
    let id = place(&mut world, LANE.0, LANE.1);
    world.troops.get_mut(&id).unwrap().protected_until = SPAWN_PROTECTION;

    shoot(&mut world, id);
    run(&mut world, 0.15);

    assert_eq!(world.troops[&id].hp, MAX_HP);
    assert_eq!(
        world.battle.totals.special_effect, 0,
        "spawn protection is no Borrow Checker block"
    );
}

#[test]
fn base_troops_top_the_side_up_to_twenty_without_respawning() {
    let mut world = world(20);
    run(&mut world, 0.05);
    assert_eq!((world.alive(), world.battle.totals.fielded), (20, 20));

    let dead = *world.troops.keys().next().unwrap();
    world.died(dead);
    world.troops.get_mut(&dead).unwrap().alive = false;
    run(&mut world, 0.05);

    assert!(!world.troops.contains_key(&dead));
    assert_eq!(
        (world.alive(), world.troops.len(), world.battle.totals.fielded),
        (20, 20, 21)
    );
}

#[test]
fn reinforcements_stop_at_the_cap_and_wait_a_second_per_address() {
    let (mut world, hand) = world_at(3, HALF_PAST);
    run(&mut world, 0.05);
    let (home, office): (IpAddr, IpAddr) = ("10.0.0.1".parse().unwrap(), "10.0.0.2".parse().unwrap());

    for address in [home, office] {
        let troop = world.reinforce(address, CLASS_GRUNT).unwrap();
        let zone = &world.map.spawns.crustaceanz;
        assert!(
            troop.flags & FLAG_REINFORCEMENT != 0
                && troop.flags & FLAG_PROTECTED != 0
                && (zone.x..=zone.x + zone.w).contains(&troop.x),
            "{troop:?}"
        );
    }

    tick_clock(&hand, 0.4);
    assert!(
        matches!(world.reinforce(home, CLASS_GRUNT), Err(NotAdded::Wait(wait)) if near(wait, 0.6)),
        "a second troop 400 ms later should wait 600 ms"
    );
    tick_clock(&hand, 0.6);
    assert_eq!(
        world.reinforce(home, CLASS_GRUNT),
        Err(NotAdded::Full),
        "a sixth troop past the cap of 5"
    );
    let totals = &world.battle.totals;
    assert_eq!((totals.fielded, totals.reinforcements, totals.peak_alive), (5, 2, 5));

    world.troops.values_mut().next().unwrap().alive = false;
    assert!(
        world.reinforce(home, CLASS_GRUNT).is_ok(),
        "a refused add started the cooldown"
    );
}

#[test]
fn every_hour_a_new_battle_starts_from_twenty_troops() {
    let (mut world, hand) = world_at(20, HALF_PAST + 1799.0);
    run(&mut world, 0.05);
    let old = place(&mut world, LANE.0, LANE.1);
    world.open(1);
    world.battle.totals.kills = 5;
    assert!(
        world.next_battle(Meter::default()).is_none(),
        "a new battle before the hour"
    );

    tick_clock(&hand, 1.0);
    let last = world.next_battle(Meter::default()).expect("no final stats");
    run(&mut world, 0.05);

    assert!(
        last.r#final && last.totals.kills == 5 && last.veteran.is_some(),
        "{last:?}"
    );
    assert_eq!(world.battle.id, 1_796_655_600);
    assert!(!world.troops.contains_key(&old));
    assert_eq!(
        (world.alive(), world.battle.totals.kills, world.battle.totals.fielded),
        (20, 0, 20)
    );
}

#[test]
fn the_ace_counts_from_the_hour_and_keeps_kills_landed_after_it_died() {
    let (mut world, hand) = world_at(0, HALF_PAST);
    let first = place(&mut world, LANE.0, LANE.1);
    let second = place(&mut world, LANE.0 + 100.0, LANE.1);
    let tag = world.troops[&second].tag();

    world.scored(first);
    tick_clock(&hand, 10.0);
    world.scored(second);
    let ace = world.battle.ace.clone().unwrap();
    assert!(
        ace.id == first && near(ace.at, 1800.0),
        "{ace:?} on a tie, want the first to one kill"
    );

    world.troops.get_mut(&second).unwrap().alive = false;
    run(&mut world, 0.05);
    tick_clock(&hand, 10.0);
    world.scored(second);

    let ace = world.battle.ace.clone().unwrap();
    assert!(
        ace.id == second && ace.kills == 2 && near(ace.at, 1820.0) && ace.tag == tag,
        "{ace:?}"
    );
}

#[test]
fn the_veteran_is_the_longest_life_alive_or_dead() {
    let mut world = world(0);
    let early = place(&mut world, LANE.0, LANE.1);
    run(&mut world, 10.0);
    let late = place(&mut world, LANE.0 + 100.0, LANE.1);

    world.died(early);
    world.troops.get_mut(&early).unwrap().alive = false;
    run(&mut world, 5.0);
    world.check_veterans();
    let veteran = world.battle.veteran.clone().unwrap();
    assert!(veteran.id == early && near(veteran.seconds, 10.0), "{veteran:?}");

    run(&mut world, 6.0);
    world.check_veterans();
    let veteran = world.battle.veteran.clone().unwrap();
    assert!(veteran.id == late && near(veteran.seconds, 11.0), "{veteran:?}");
}

#[test]
fn hits_and_kills_reported_by_the_peer_are_counted_for_this_battle_only() {
    let mut world = world(0);
    let id = place(&mut world, LANE.0, LANE.1);
    steer(&world, id, fire());
    run(&mut world, 0.05);
    steer(&world, id, Input::default());
    let bullet = world.bullets.list[0].id;
    let stranger = CRUSTACEAN_BIT | 999;

    world.receive(LinkTick {
        tick: 1,
        troops: Vec::new(),
        events: vec![
            Event::Hit {
                bullet_id: bullet,
                shooter_id: id,
                victim_id: ENEMY,
            },
            Event::Kill {
                bullet_id: bullet,
                shooter_id: id,
                victim_id: ENEMY,
            },
            Event::Hit {
                bullet_id: stranger,
                shooter_id: stranger,
                victim_id: ENEMY + 1,
            },
            Event::Kill {
                bullet_id: stranger,
                shooter_id: stranger,
                victim_id: ENEMY + 1,
            },
        ],
    });

    let totals = &world.battle.totals;
    assert_eq!(
        (totals.shots, totals.hits, totals.kills),
        (1, 1, 1),
        "nothing for the last hour's shooter"
    );
    assert!(world.bullets.list.is_empty(), "the bullet that hit is still flying");
}

#[test]
fn a_troop_with_no_enemy_in_sight_marches_toward_the_nearest() {
    let mut world = world(0);
    let id = place(&mut world, LANE.0, LANE.1);
    world.peer.troops.insert(ENEMY, gopher(ENEMY, LANE.0, 1500.0, MAX_HP));
    world
        .peer
        .troops
        .insert(ENEMY + 1, gopher(ENEMY + 1, 4000.0, 200.0, MAX_HP));

    let (input, steer) = world.decide(&world.troops[&id]);

    assert!(steer && !input.fire && near(input.move_angle, FRAC_PI_2), "{input:?}");
}

#[test]
fn a_wounded_crab_raises_borrow_checker() {
    let mut world = world(0);
    let id = place(&mut world, LANE.0, LANE.1);
    world
        .peer
        .troops
        .insert(ENEMY, gopher(ENEMY, LANE.0 + 400.0, LANE.1, MAX_HP));

    let (input, _) = world.decide(&world.troops[&id]);
    assert!(input.fire && !input.special, "{input:?} at full health");

    world.troops.get_mut(&id).unwrap().hp = 60;
    let (input, _) = world.decide(&world.troops[&id]);
    assert!(input.fire && input.special, "{input:?} at 60 HP");

    // A Heavy shields at 60% of its 250 HP.
    let heavy = place_as(&mut world, CLASS_HEAVY, LANE.0, LANE.1 + 50.0);
    world.troops.get_mut(&heavy).unwrap().hp = 151;
    let (input, _) = world.decide(&world.troops[&heavy]);
    assert!(!input.special, "{input:?} heavy at 151 HP");
    world.troops.get_mut(&heavy).unwrap().hp = 150;
    let (input, _) = world.decide(&world.troops[&heavy]);
    assert!(input.special, "{input:?} heavy at 150 HP");
}

#[test]
fn a_view_sees_only_what_is_inside_it_nearest_the_center_first() {
    let mut world = world(0);
    let center = place(&mut world, 1000.0, 1000.0);
    let margin = place(&mut world, 1650.0, 1000.0);
    place(&mut world, 2500.0, 1000.0);
    world.peer.troops.insert(ENEMY, gopher(ENEMY, 1100.0, 1000.0, MAX_HP));
    world
        .peer
        .troops
        .insert(ENEMY + 1, gopher(ENEMY + 1, 1050.0, 1000.0, 0));
    world.battle.ace_id = margin;

    let frame = world.view(View {
        x: 500.0,
        y: 700.0,
        w: 1000.0,
        h: 600.0,
    });

    let ids: Vec<u32> = frame.troops.iter().map(|troop| troop.id).collect();
    assert_eq!(
        ids,
        [center, ENEMY, margin],
        "the center, the living Gopher, then the margin"
    );
    assert_eq!(frame.ace, margin);
}

#[test]
fn mirrors_follow_the_peers_ticks_and_leave_with_the_link() {
    let mut world = world(0);
    place(&mut world, 7500.0, 1600.0);
    world.open(1);
    let ids = |world: &World| -> Vec<u32> {
        let mut ids: Vec<u32> = world.dots().iter().map(|dot| u32::from(dot.faction)).collect();
        ids.sort_unstable();
        ids
    };

    let posing = gopher(CRUSTACEAN_BIT | 99, 300.0, 300.0, MAX_HP);
    world.receive(LinkTick {
        tick: 1,
        troops: vec![gopher(1, 100.0, 100.0, MAX_HP), gopher(2, 200.0, 200.0, MAX_HP), posing],
        events: Vec::new(),
    });
    assert_eq!(ids(&world), [0, 0, 1], "both Gophers and no Crustacean posing as one");

    world.receive(LinkTick {
        tick: 2,
        troops: vec![gopher(2, 200.0, 200.0, MAX_HP)],
        events: Vec::new(),
    });
    assert_eq!(ids(&world), [0, 1], "the missing Gopher gone");

    world.close_link(1);
    assert_eq!(ids(&world), [1], "only the Crustacean after the link dropped");
}

#[test]
fn the_first_claim_on_a_crustacean_power_up_wins() {
    let mut world = world(0);
    world.open(1);
    world.peer.outbox.clear();
    let id = world.power_ups[0].id;

    world.receive(LinkTick {
        tick: 1,
        troops: Vec::new(),
        events: vec![
            Event::Claim {
                power_up_id: id,
                troop_id: 1,
            },
            Event::Claim {
                power_up_id: id,
                troop_id: 2,
            },
        ],
    });

    let pickups = sent(&world, |event| matches!(event, Event::Pickup { .. }));
    assert_eq!(
        pickups,
        [Event::Pickup {
            power_up_id: id,
            troop_id: 1
        }]
    );
    assert!(!world.power_ups[0].waiting);
}

#[test]
fn claiming_a_gopher_power_up_waits_for_its_owner() {
    let mut world = world(0);
    let (spot_id, x, y) = (
        world.peer.power_ups[0].id,
        world.peer.power_ups[0].x,
        world.peer.power_ups[0].y,
    );
    let id = place(&mut world, x, y);
    world.open(1);
    let claims = |world: &World| sent(world, |event| matches!(event, Event::Claim { .. })).len();

    run(&mut world, 0.5);
    assert_eq!(claims(&world), 0, "a claim before the owner spawned it");

    world.receive(LinkTick {
        tick: 1,
        troops: Vec::new(),
        events: vec![Event::Spawn { power_up_id: spot_id }],
    });
    run(&mut world, 0.5);
    assert_eq!(claims(&world), 1, "want one claim until the owner answers");
    run(&mut world, 1.0);
    assert_eq!(claims(&world), 2, "want a second claim once the first went unanswered");

    world.receive(LinkTick {
        tick: 2,
        troops: Vec::new(),
        events: vec![Event::Pickup {
            power_up_id: spot_id,
            troop_id: id,
        }],
    });
    let troop = &world.troops[&id];
    assert!(active(world.now, troop.speed_until.max(troop.rapid_until)));
    assert_eq!(world.battle.totals.power_ups, 1);
    assert!(!world.peer.power_ups[0].waiting);
}

#[test]
fn the_peers_stats_join_the_battle_and_stale_ones_are_ignored() {
    let mut world = world(0);
    let ours = place(&mut world, 7500.0, 1600.0);
    world.open(1);
    world.battle.ace = Some(Ace {
        id: ours,
        tag: "Calm Crab".to_owned(),
        faction: Faction::Crustaceanz,
        class: "grunt".to_owned(),
        kills: 3,
        at: 50.0,
    });
    world.battle.veteran = Some(Veteran {
        id: ours,
        tag: "Calm Crab".to_owned(),
        faction: Faction::Crustaceanz,
        seconds: 100.0,
    });
    let stats = LinkStats {
        battle: world.battle.id,
        process: "p1".to_owned(),
        r#final: false,
        totals: Totals {
            kills: 4,
            ..Totals::default()
        },
        ace: Some(Ace {
            id: ENEMY,
            tag: "Brave Gopher".to_owned(),
            faction: Faction::Gopherz,
            class: "grunt".to_owned(),
            kills: 3,
            at: 40.0,
        }),
        class_aces: PerClass::default(),
        veteran: Some(Veteran {
            id: ENEMY,
            tag: "Brave Gopher".to_owned(),
            faction: Faction::Gopherz,
            seconds: 90.0,
        }),
        viewers: 2,
        meter: Meter {
            runtime: "go".to_owned(),
            ..Meter::default()
        },
        runtime: Runtime {
            peak_troops: 25,
            ..Runtime::default()
        },
        lead: Some(LeadCount {
            changes: 3,
            biggest: None,
        }),
    };

    world.peer_stats(stats.clone());
    world.peer_stats(LinkStats {
        battle: world.battle.id - 3600,
        totals: Totals {
            kills: 99,
            ..Totals::default()
        },
        ..stats
    });
    let battle = world.merged(None);

    assert_eq!(battle.factions.gopherz.kills, 4);
    assert_eq!(battle.runtime.gopherz.map(|runtime| runtime.peak_troops), Some(25));
    assert_eq!(battle.meters.gopherz.map(|meter| meter.runtime), Some("go".to_owned()));
    assert_eq!(
        battle.ace.map(|ace| ace.id),
        Some(ENEMY),
        "the Gopher got to 3 kills first"
    );
    assert_eq!(battle.veteran.map(|veteran| veteran.id), Some(ours));
    assert_eq!((battle.viewers, battle.lead_changes), (2, 3));
}

#[test]
fn a_message_budget_allows_a_burst_then_refills_at_sixty_a_second() {
    let start = Instant::now();
    let spend_all = |budget: &mut Budget, now: Instant| (0..).take_while(|_| budget.spend(now)).count();

    let mut budget = Budget::full(start);
    assert_eq!(spend_all(&mut budget, start), 200);
    assert_eq!(spend_all(&mut budget, start + std::time::Duration::from_secs(1)), 60);
    assert_eq!(
        spend_all(&mut budget, start + std::time::Duration::from_secs(3600)),
        200
    );
}

/// Adds a Crustacean of the class with no task and no spawn protection.
fn place_as(world: &mut World, class: u8, x: f64, y: f64) -> u32 {
    let id = world.add(class, false);
    let troop = world.troops.get_mut(&id).unwrap();
    (troop.x, troop.y, troop.protected_until) = (x, y, 0.0);
    id
}

/// Sends the world a Gopher bullet of the class at the troop from 100 units to its right.
fn fire_at(world: &mut World, id: u32, class: u8, dy: f64) {
    let (x, y) = (world.troops[&id].x, world.troops[&id].y);
    world.bullets.next_id += 1;
    world.receive(LinkTick {
        tick: 1,
        troops: Vec::new(),
        events: vec![Event::Bullet {
            bullet_id: world.bullets.next_id,
            shooter_id: ENEMY,
            x: x + 100.0,
            y: y + dy,
            angle: PI,
            class,
            flags: 0,
        }],
    });
}

#[test]
fn each_class_spawns_with_its_hp_and_walks_at_its_speed() {
    for (class, hp, speed) in [
        (CLASS_GRUNT, 100, 260.0),
        (CLASS_HEAVY, 250, 170.0),
        (CLASS_SCOUT, 50, 360.0),
        (CLASS_SNIPER, 80, 220.0),
        (CLASS_MEDIC, 100, 260.0),
    ] {
        let mut world = world(0);
        let id = place_as(&mut world, class, LANE.0, LANE.1);
        assert_eq!((world.troops[&id].hp, world.troops[&id].class), (hp, class));
        steer(&world, id, walk(0.0));

        run(&mut world, 1.0);

        let x = world.troops[&id].x;
        assert!(near(x, LANE.0 + speed), "{} walked to x {x}", class_of(class).name);
    }
}

#[test]
fn a_bullet_hits_with_its_shooters_damage_against_the_victims_size() {
    let mut world = world(0);
    let grunt = place_as(&mut world, CLASS_GRUNT, LANE.0, LANE.1);
    let heavy = place_as(&mut world, CLASS_HEAVY, LANE.0 + 600.0, LANE.1);

    fire_at(&mut world, grunt, CLASS_SNIPER, 0.0);
    // 30 units off center passes a grunt (radius 20) and hits a heavy (radius 40).
    fire_at(&mut world, grunt, CLASS_GRUNT, 30.0);
    fire_at(&mut world, heavy, CLASS_GRUNT, 30.0);
    run(&mut world, 0.25);

    assert_eq!((world.troops[&grunt].hp, world.troops[&heavy].hp), (40, 230));
}

#[test]
fn a_bullet_stops_at_its_shooters_range() {
    let mut world = world(0);
    world.receive(LinkTick {
        tick: 1,
        troops: Vec::new(),
        events: vec![Event::Bullet {
            bullet_id: 1,
            shooter_id: ENEMY,
            x: LANE.0,
            y: LANE.1,
            angle: 0.0,
            class: CLASS_SCOUT,
            flags: 0,
        }],
    });

    run(&mut world, 0.75);
    assert_eq!(world.bullets.list.len(), 1, "a scout bullet stopped before 700 units");
    run(&mut world, 0.05);
    assert!(world.bullets.list.is_empty(), "a scout bullet flew past 700 units");
}

#[test]
fn a_heavy_takes_thirteen_grunt_hits_and_a_scout_three() {
    for (class, hits) in [(CLASS_HEAVY, 13), (CLASS_SCOUT, 3)] {
        let mut world = world(0);
        let id = place_as(&mut world, class, LANE.0, LANE.1);
        for hit in 1..=hits {
            shoot(&mut world, id);
            run(&mut world, 0.15);
            let alive = world.troops.get(&id).is_some_and(|troop| troop.alive);
            assert_eq!(alive, hit < hits, "{} after {hit} hits", class_of(class).name);
        }
    }
}

#[test]
fn a_medic_heals_allies_in_range_up_to_their_max_but_never_itself() {
    let mut world = world(0);
    let medic = place_as(&mut world, CLASS_MEDIC, LANE.0, LANE.1);
    place_as(&mut world, CLASS_MEDIC, LANE.0 + 50.0, LANE.1 + 60.0);
    let in_range = place_as(&mut world, CLASS_HEAVY, LANE.0 + 140.0, LANE.1);
    let far = place_as(&mut world, CLASS_GRUNT, LANE.0 + 400.0, LANE.1);
    let full = place_as(&mut world, CLASS_SCOUT, LANE.0, LANE.1 + 100.0);
    let alone = place_as(&mut world, CLASS_MEDIC, 250.0, 2300.0);
    for (id, hp) in [(medic, 50), (in_range, 100), (far, 50), (full, 48), (alone, 50)] {
        world.troops.get_mut(&id).unwrap().hp = hp;
    }

    run(&mut world, 2.0);

    // The other Medic heals the first one, and two Medics heal at one Medic's rate.
    let hp = |id: u32| world.troops[&id].hp;
    assert_eq!((hp(medic), hp(in_range), hp(far), hp(full)), (60, 110, 50, 50));
    assert_eq!(hp(alone), 50, "a lone medic healed itself");
}

/// The classes of the troops added after the ID `after`, in the order they came.
fn new_classes(world: &World, after: u32) -> Vec<u8> {
    let mut troops: Vec<_> = world.troops.values().filter(|troop| troop.id > after).collect();
    troops.sort_by_key(|troop| troop.id);
    troops.iter().map(|troop| troop.class).collect()
}

#[test]
fn the_class_rotation_continues_through_refills_and_restarts_each_battle() {
    let (mut world, hand) = world_at(20, HALF_PAST + 1740.0);
    run(&mut world, 0.05);
    let last = world.troops.keys().max().copied().unwrap();
    let scouts: Vec<u32> = world
        .troops
        .values()
        .filter(|troop| troop.class == CLASS_SCOUT)
        .map(|troop| troop.id)
        .collect();
    for id in scouts {
        world.died(id);
        world.troops.get_mut(&id).unwrap().alive = false;
    }
    run(&mut world, 0.1);

    assert_eq!(new_classes(&world, last), [CLASS_GRUNT, CLASS_HEAVY], "refill");

    let last = world.troops.keys().max().copied().unwrap();
    tick_clock(&hand, 60.0);
    world.next_battle(Meter::default());
    run(&mut world, 0.05);
    let fresh = new_classes(&world, last);
    assert!(
        fresh.len() == 20 && fresh[..3] == [CLASS_GRUNT, CLASS_HEAVY, CLASS_GRUNT],
        "new battle {fresh:?}"
    );
}

#[test]
fn the_bullet_search_covers_the_largest_class() {
    let largest = (0..5).map(|class| class_of(class).radius).fold(0.0, f64::max);
    assert!(near(MAX_RADIUS, largest), "MAX_RADIUS {MAX_RADIUS}, largest {largest}");
}

#[test]
fn base_troops_take_the_class_rotation() {
    let mut world = world(20);
    run(&mut world, 0.05);

    let mut counts = [0; 5];
    for troop in world.troops.values() {
        counts[usize::from(troop.class)] += 1;
    }
    assert_eq!(counts, [12, 2, 2, 2, 2]);
    let classes = &world.battle.totals.classes;
    assert_eq!((classes.grunt.fielded, classes.medic.fielded), (12, 2));
}

#[test]
fn kills_deaths_and_aces_are_counted_per_class() {
    let mut world = world(0);
    let sniper = place_as(&mut world, CLASS_SNIPER, LANE.0, LANE.1);
    let grunt = place_as(&mut world, CLASS_GRUNT, LANE.0 + 200.0, LANE.1);
    let heavy = place_as(&mut world, CLASS_HEAVY, LANE.0 + 400.0, LANE.1);

    world.scored(sniper);
    world.scored(sniper);
    world.scored(grunt);
    world.died(heavy);
    world.troops.get_mut(&heavy).unwrap().alive = false;
    let stats = world.link_stats(false, Meter::default());

    let classes = &stats.totals.classes;
    assert_eq!(
        (
            classes.sniper.kills,
            classes.grunt.kills,
            classes.heavy.deaths,
            classes.heavy.fielded
        ),
        (2, 1, 1, 1)
    );
    let aces = &stats.class_aces;
    assert_eq!(
        aces.sniper.as_ref().map(|ace| (ace.id, ace.class.as_str())),
        Some((sniper, "sniper"))
    );
    assert_eq!(aces.grunt.as_ref().map(|ace| ace.id), Some(grunt));
    assert!(aces.heavy.is_none());
    assert_eq!(
        stats.ace.map(|ace| (ace.id, ace.class)),
        Some((sniper, "sniper".to_owned()))
    );
}

#[test]
fn our_bullets_tell_the_peer_their_class_and_flags() {
    let mut world = world(0);
    let id = place_as(&mut world, CLASS_SNIPER, LANE.0, LANE.1);
    world.troops.get_mut(&id).unwrap().rapid_until = 100.0;
    world.open(1);
    steer(&world, id, fire());

    run(&mut world, 0.05);

    let bullets = sent(&world, |event| matches!(event, Event::Bullet { .. }));
    assert!(
        matches!(bullets.as_slice(), [Event::Bullet { class: CLASS_SNIPER, flags, .. }] if flags & FLAG_RAPID != 0),
        "{bullets:?}"
    );
}

#[test]
fn a_medic_walks_to_a_hurt_ally_and_a_sniper_keeps_its_distance() {
    let mut world = world(0);
    let medic = place_as(&mut world, CLASS_MEDIC, LANE.0, LANE.1);
    let hurt = place_as(&mut world, CLASS_GRUNT, LANE.0, LANE.1 + 400.0);
    world.troops.get_mut(&hurt).unwrap().hp = 40;

    let (input, wander) = world.decide(&world.troops[&medic]);
    assert!(
        !wander && input.move_power > 0 && near(input.move_angle, FRAC_PI_2),
        "{input:?}"
    );

    let sniper = place_as(&mut world, CLASS_SNIPER, 3000.0, 2500.0);
    let grunt = place_as(&mut world, CLASS_GRUNT, 3000.0, 2600.0);
    world.peer.troops.insert(ENEMY, gopher(ENEMY, 3800.0, 2500.0, MAX_HP));

    let (input, _) = world.decide(&world.troops[&sniper]);
    assert!(
        input.fire && !near(input.move_angle, input.aim_angle),
        "sniper {input:?}"
    );
    let (input, _) = world.decide(&world.troops[&grunt]);
    assert!(input.fire && near(input.move_angle, input.aim_angle), "grunt {input:?}");
}

#[test]
fn each_class_waits_its_own_time_per_address() {
    let (mut world, hand) = world_at(0, HALF_PAST);
    world.sides.max = 100;
    let home: IpAddr = "10.0.0.1".parse().unwrap();
    for class in [CLASS_GRUNT, CLASS_HEAVY, CLASS_SCOUT, CLASS_SNIPER, CLASS_MEDIC] {
        let troop = world.reinforce(home, class).unwrap();
        assert_eq!((troop.class, troop.hp), (class, class_of(class).hp));
    }

    tick_clock(&hand, 1.0);
    for (class, wait) in [
        (CLASS_SCOUT, 1.0),
        (CLASS_SNIPER, 2.0),
        (CLASS_MEDIC, 2.0),
        (CLASS_HEAVY, 4.0),
    ] {
        assert!(
            matches!(world.reinforce(home, class), Err(NotAdded::Wait(left)) if near(left, wait)),
            "{} should wait {wait} s",
            class_of(class).name
        );
    }
    assert!(world.reinforce(home, CLASS_GRUNT).is_ok(), "a grunt a second later");
}

#[test]
fn a_side_fields_at_most_twenty_heavies_and_a_refused_add_starts_no_wait() {
    let (mut world, hand) = world_at(0, HALF_PAST);
    world.sides.max = 100;
    for i in 0..20_u8 {
        assert!(
            world.reinforce(IpAddr::from([10, 0, 0, i]), CLASS_HEAVY).is_ok(),
            "heavy {i}"
        );
    }
    let late = IpAddr::from([10, 0, 1, 1]);

    assert_eq!(world.reinforce(late, CLASS_HEAVY), Err(NotAdded::ClassFull));
    assert!(
        world.reinforce(late, CLASS_GRUNT).is_ok(),
        "a grunt from the refused address"
    );
    let heavy = world
        .troops
        .values_mut()
        .find(|troop| troop.class == CLASS_HEAVY)
        .unwrap();
    heavy.alive = false;
    tick_clock(&hand, 0.001);
    assert!(
        world.reinforce(late, CLASS_HEAVY).is_ok(),
        "a heavy after one died, with no wait"
    );
}

// The power-up and airdrop rules from protocol/PROTOCOL.md: a medkit heals 50, damage doubles a
// bullet's damage for 8 s, an overshield absorbs the next 40 damage, a rally banner gives allies
// within 400 units Speed for 4 s, and a ricochet bullet bounces once.

fn applied(world: &mut World, id: u32, kind: PowerUpKind) {
    let now = world.now;
    let troop = world.troops.get_mut(&id).unwrap();
    apply(troop, kind, now, &mut world.battle.totals);
    if kind == PowerUpKind::Rally {
        world.rally(id);
    }
}

/// Fires a Gopher grunt bullet with the flags at the troop from 100 units to its right.
fn shoot_with(world: &mut World, id: u32, flags: u8) {
    shoot(world, id);
    world.bullets.list.last_mut().unwrap().flags = flags;
}

#[test]
fn a_medkit_heals_fifty_up_to_the_class_hp() {
    let mut world = world(0);
    let grunt = place(&mut world, LANE.0, LANE.1);
    let heavy = place_as(&mut world, CLASS_HEAVY, 250.0, 300.0);
    world.troops.get_mut(&grunt).unwrap().hp = 30;
    world.troops.get_mut(&heavy).unwrap().hp = 180;
    let hps = |world: &World| (world.troops[&grunt].hp, world.troops[&heavy].hp);

    applied(&mut world, grunt, PowerUpKind::Medkit);
    applied(&mut world, heavy, PowerUpKind::Medkit);
    assert_eq!(hps(&world), (80, 230));

    applied(&mut world, grunt, PowerUpKind::Medkit);
    applied(&mut world, heavy, PowerUpKind::Medkit);
    assert_eq!(hps(&world), (100, 250), "want the class HP");
}

#[test]
fn damage_doubles_the_bullets_fired_in_the_next_eight_seconds() {
    let mut world = world(0);
    let victim = place(&mut world, LANE.0, LANE.1);
    shoot_with(&mut world, victim, FLAG_DAMAGE);
    run(&mut world, 0.15);
    assert_eq!(world.troops[&victim].hp, MAX_HP - 40);

    let shooter = place(&mut world, 250.0, 300.0);
    world.open(1);
    applied(&mut world, shooter, PowerUpKind::Damage);
    steer(&world, shooter, fire());
    run(&mut world, 7.95);
    steer(&world, shooter, Input::default());
    run(&mut world, 0.05);
    steer(&world, shooter, fire());
    run(&mut world, 0.05);

    let flags: Vec<u8> = sent(&world, |event| matches!(event, Event::Bullet { .. }))
        .into_iter()
        .map(|event| match event {
            Event::Bullet { flags, .. } => flags & FLAG_DAMAGE,
            _ => unreachable!(),
        })
        .collect();
    let (last, earlier) = flags.split_last().unwrap();
    assert!(
        earlier.iter().all(|&flag| flag != 0) && *last == 0,
        "damage flags {flags:?}, want set for 8 s and clear after"
    );
}

#[test]
fn an_overshield_absorbs_forty_damage_then_breaks() {
    let mut world = world(0);
    let id = place(&mut world, LANE.0, LANE.1);
    applied(&mut world, id, PowerUpKind::Overshield);

    let mut seen = Vec::new();
    for _ in 0..3 {
        shoot_with(&mut world, id, 0);
        run(&mut world, 0.15);
        let troop = &world.troops[&id];
        seen.push((troop.hp, troop.flags(world.now) & FLAG_OVERSHIELD != 0));
    }
    assert_eq!(seen, [(100, true), (100, false), (80, false)]);

    applied(&mut world, id, PowerUpKind::Overshield);
    shoot_with(&mut world, id, FLAG_DAMAGE);
    run(&mut world, 0.15);
    applied(&mut world, id, PowerUpKind::Overshield);
    let troop = &world.troops[&id];
    assert_eq!((troop.hp, troop.overshield), (80, 40), "want a fresh overshield");
}

#[test]
fn a_rally_banner_gives_allies_within_four_hundred_units_speed_for_four_seconds() {
    let mut world = world(0);
    let bearer = place(&mut world, LANE.0, LANE.1);
    let near_ally = place(&mut world, LANE.0 + 399.0, LANE.1);
    let far = place(&mut world, LANE.0 + 401.0, LANE.1);
    let long = place(&mut world, LANE.0, LANE.1 + 100.0);
    applied(&mut world, long, PowerUpKind::Speed);
    run(&mut world, 1.0);
    let fast = |world: &World, id: u32| active(world.now, world.troops[&id].speed_until);

    applied(&mut world, bearer, PowerUpKind::Rally);
    assert!(fast(&world, bearer) && fast(&world, near_ally) && !fast(&world, far));
    run(&mut world, 3.95);
    assert!(fast(&world, near_ally), "rally Speed wore off before 4 s");
    run(&mut world, 0.05);
    assert!(
        !fast(&world, near_ally) && fast(&world, long),
        "rally Speed lasted past 4 s, or cut short a longer Speed"
    );
}

#[test]
fn a_ricochet_bullet_bounces_once_at_the_mirrored_angle() {
    let mut world = world(0);
    // A 1000 × 1000 box with a wall from x 600 to 700 across it.
    world.map = serde_json::from_value(serde_json::json!({
        "arena": "forest", "width": 1000, "height": 1000,
        "spawns": { "gopherz": { "x": 0, "y": 0, "w": 10, "h": 10 }, "crustaceanz": { "x": 0, "y": 0, "w": 10, "h": 10 } },
        "obstacles": [{ "kind": "rect", "x": 600, "y": 0, "w": 100, "h": 1000 }],
        "powerUps": [], "zones": [], "airdrops": [], "fog": false, "sandstorm": false
    }))
    .unwrap();
    world.map.index();
    let crab = |id: u32, y: f64, flags: u8| Shot {
        id: CRUSTACEAN_BIT | id,
        shooter: CRUSTACEAN_BIT | id,
        faction: 1,
        class: CLASS_GRUNT,
        flags,
        x: 900.0,
        y,
        angle: PI / 6.0,
        traveled: 0.0,
        bounced: false,
        blocked: Vec::new(),
    };
    world.bullets.list = vec![crab(1, 500.0, FLAG_RICOCHET), crab(2, 400.0, 0)];

    // The right edge is 100 / cos 30° ≈ 115.5 units away, three steps of 45.
    run(&mut world, 0.15);
    let [shot] = world.bullets.list.as_slice() else {
        panic!(
            "bullets {:?}, want only the ricochet one past the edge",
            world.bullets.list
        );
    };
    assert!(
        shot.id == CRUSTACEAN_BIT | 1
            && near(shot.angle, 5.0 * PI / 6.0)
            && near(shot.x, 999.5)
            && near(shot.y, 500.0 + 100.0 * (PI / 6.0).tan()),
        "bounced to {shot:?}, want (999.5, 557.7) at 5π/6"
    );

    // The wall's right face at x 700 is 299.5 / cos 30° ≈ 345.8 units on, well inside the range.
    run(&mut world, 0.35);
    assert_eq!(
        world.bullets.list.len(),
        1,
        "the ricochet bullet stopped before the wall"
    );
    run(&mut world, 0.1);
    assert!(world.bullets.list.is_empty(), "the bullet went on past its second wall");
}

#[test]
fn the_airdrop_lands_every_ten_minutes_and_the_sides_take_turns_owning_it() {
    let (mut world, hand) = world_at(0, HALF_PAST - 1800.0);
    world.open(1);
    // Gopherz's clock runs 2 s ahead, so its first crate arrives before the battle starts here.
    tick_clock(&hand, -2.0);
    world.receive(LinkTick {
        tick: 1,
        troops: Vec::new(),
        events: vec![Event::Spawn {
            power_up_id: AIRDROP_GOPHERZ,
        }],
    });
    tick_clock(&hand, 2.0);
    run(&mut world, 0.05);

    let drops = world.map.airdrops.clone();
    let theirs = |world: &World| world.peer.power_ups.last().unwrap().clone();
    let ours = |world: &World| world.power_ups.last().unwrap().clone();
    let crate_ = theirs(&world);
    assert!(
        crate_.waiting && crate_.y == drops[0].y && crate_.kind == PowerUpKind::Ricochet,
        "Gopherz crate {crate_:?}, want a waiting ricochet crate at {:?}",
        drops[0]
    );
    assert!(!ours(&world).waiting);

    tick_clock(&hand, 600.0);
    run(&mut world, 0.05);
    let crate_ = ours(&world);
    assert!(
        crate_.waiting
            && crate_.id == AIRDROP_CRUSTACEANZ
            && crate_.y == drops[1].y
            && crate_.kind == PowerUpKind::Overshield,
        "second drop {crate_:?}, want our overshield crate at {:?}",
        drops[1]
    );
    assert!(!theirs(&world).waiting, "the second drop didn't replace the first");
    world.receive(LinkTick {
        tick: 2,
        troops: Vec::new(),
        events: vec![Event::Spawn {
            power_up_id: AIRDROP_GOPHERZ,
        }],
    });
    assert!(
        !theirs(&world).waiting,
        "a late spawn for the first drop brought its crate back"
    );
    let crates = sent(&world, |event| {
        matches!(
            event,
            Event::Spawn {
                power_up_id: AIRDROP_CRUSTACEANZ
            }
        )
    });
    assert_eq!(crates.len(), 1);
    let airdrop = world.merged(None).airdrop.unwrap();
    assert!(airdrop.kind == "overshield" && airdrop.y == drops[1].y, "{airdrop:?}");

    let id = place(&mut world, crate_.x, crate_.y);
    run(&mut world, 0.05);
    assert!(!ours(&world).waiting && world.troops[&id].overshield == 40);
    run(&mut world, 21.0);
    assert!(
        !ours(&world).waiting && world.merged(None).airdrop.is_none(),
        "the crate came back"
    );

    tick_clock(&hand, 600.0);
    run(&mut world, 0.05);
    assert!(!ours(&world).waiting, "the third drop is Gopherz's");
}

/// Swaps the battlefield for another arena's map, as the hour would.
fn on_arena(world: &mut World, arena: &str) {
    world.map = Map::load(arena).unwrap();
}

/// The first zone of the kind on the Crustaceanz half of the arena's map.
fn zone_of(world: &World, kind: ZoneKind) -> Zone {
    world
        .map
        .zones
        .iter()
        .find(|zone| zone.kind == kind && zone.x > world.map.width / 2.0)
        .cloned()
        .unwrap()
}

#[test]
fn at_the_hour_the_next_battle_loads_the_next_arena() {
    let (mut world, hand) = world_at(20, HALF_PAST + 1799.0);
    world.open(1);
    run(&mut world, 0.05);
    assert_eq!(world.map.arena, "forest");

    tick_clock(&hand, 1.0);
    world.next_battle(Meter::default());
    run(&mut world, 0.05);

    let desert = Map::load("desert").unwrap();
    assert_eq!(
        (world.map.arena.as_str(), world.merged(None).arena.as_str()),
        ("desert", "desert")
    );
    let (ours, theirs) = (&world.power_ups[0], &world.peer.power_ups[0]);
    assert!(ours.x == desert.power_ups[1].x && ours.waiting, "{ours:?}");
    assert!(theirs.x == desert.power_ups[0].x && theirs.waiting, "{theirs:?}");
    let zone = &desert.spawns.crustaceanz;
    for troop in world.troops.values() {
        assert!(
            troop.x >= zone.x && troop.x <= zone.x + zone.w && troop.y >= zone.y && troop.y <= zone.y + zone.h,
            "troop at ({}, {}), want inside {zone:?}",
            troop.x,
            troop.y
        );
    }
}

#[test]
fn on_ice_a_troop_speeds_up_slowly_and_slides_after_it_stops() {
    let mut world = world(0);
    on_arena(&mut world, "snow");
    let ice = zone_of(&world, ZoneKind::Ice);
    let start = ice.x + 40.0;
    let id = place(&mut world, start, ice.y + ice.h / 2.0);
    steer(&world, id, walk(0.0));

    run(&mut world, 0.2);
    let moved = world.troops[&id].x - start;
    assert!(
        moved < 26.0,
        "moved {moved} in 0.2 s on ice, want under half the 52 units on ground"
    );
    run(&mut world, 0.8);
    let stopped_at = world.troops[&id].x;
    steer(&world, id, Input::default());
    run(&mut world, 0.5);
    let x = world.troops[&id].x;
    assert!(
        x - stopped_at >= 50.0,
        "slid {} units in 0.5 s after stopping",
        x - stopped_at
    );
    assert!(
        x <= ice.x + ice.w,
        "the troop slid off the ice zone; the test's numbers are off"
    );
}

#[test]
fn in_water_a_troop_wades_at_half_speed() {
    let mut world = world(0);
    on_arena(&mut world, "swamp");
    let water = zone_of(&world, ZoneKind::Water);
    let start = water.x + water.w / 2.0 - 40.0;
    let id = place(&mut world, start, water.y + water.h / 2.0);
    steer(&world, id, walk(0.0));

    run(&mut world, 0.5);

    let moved = world.troops[&id].x - start;
    assert!(near(moved, 65.0), "moved {moved} in 0.5 s of water, want 65");
}

/// Whether a grunt at the open spot fights a Gopher 600 units to its left, past half of its 900
/// sight.
fn sees(world: &mut World) -> bool {
    let (x, y) = (7750.0, 300.0);
    let id = place(world, x, y);
    world.peer.troops.insert(ENEMY, gopher(ENEMY, x - 600.0, y, 100));

    world.decide(&world.troops[&id]).0.fire
}

#[test]
fn fog_and_sandstorms_halve_bot_sight() {
    let mut forest = world(0);
    let mut swamp = world(0);
    on_arena(&mut swamp, "swamp");
    // The desert hour starts at 15:00, and its sandstorm blows for the first 2 minutes of every 5.
    let (mut storm, _) = world_at(0, HALF_PAST + 1890.0);
    on_arena(&mut storm, "desert");
    let (mut calm, _) = world_at(0, HALF_PAST + 2010.0);
    on_arena(&mut calm, "desert");

    let seen = [sees(&mut forest), sees(&mut swamp), sees(&mut storm), sees(&mut calm)];
    assert_eq!(seen, [true, false, false, true], "forest, fog, sandstorm, calm desert");
    assert!(storm.merged(None).sandstorm && !calm.merged(None).sandstorm);
}
