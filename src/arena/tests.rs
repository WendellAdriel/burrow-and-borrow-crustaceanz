//! Engine tests. Expected numbers come from the v1 rules: radius 20, speed 260/s, bullets 900/s for
//! 900 units, 20 damage, a shot every 250 ms (125 ms with Rapid Fire), and a 15 s special cooldown.

use std::f64::consts::PI;

use super::engine::{BULLET_DAMAGE, MAX_HP, SHIELD_TIME, SPAWN_PROTECTION, TICK_RATE, World};
use super::fighter::{Fighter, bot_name, clean_name};
use super::{CRUSTACEAN_BIT, Event, FLAG_HUMAN, FLAG_PROTECTED, FLAG_SHIELD, Input, Map, PowerUpKind};

const ENEMY: u32 = 7;

fn world(bots: usize) -> World {
    World::new(Map::load().unwrap(), bots)
}

fn join(world: &mut World, x: f64, y: f64) -> u32 {
    let id = world.join("Ferris".to_owned());
    let fighter = world.players.get_mut(&id).unwrap();
    (fighter.x, fighter.y) = (x, y);
    id
}

fn steer(world: &World, id: u32, input: Input) {
    world.players[&id].controls.set(input);
}

fn fighter(world: &World, id: u32) -> &Fighter {
    &world.players[&id]
}

/// Steps the world at the real tick rate for the given number of seconds.
fn run(world: &mut World, seconds: f64) {
    let dt = 1.0 / f64::from(TICK_RATE);
    for _ in 0..(seconds * f64::from(TICK_RATE)).round() as usize {
        world.advance(dt);
    }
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

fn near(got: f64, want: f64) -> bool {
    (got - want).abs() < 1e-6
}

#[test]
fn players_walk_at_their_speed_and_stop_at_walls_and_edges() {
    let mut world = world(0);
    let walker = join(&mut world, 1100.0, 1250.0);
    let edge = join(&mut world, 100.0, 1000.0);
    let wall = join(&mut world, 500.0, 500.0);
    steer(&world, walker, walk(0.0));
    steer(&world, edge, walk(PI));
    steer(&world, wall, walk(0.0));

    run(&mut world, 1.0);

    let walker = fighter(&world, walker);
    assert!(
        near(walker.x, 1360.0) && near(walker.y, 1250.0),
        "walker at ({}, {})",
        walker.x,
        walker.y
    );
    assert!(
        near(fighter(&world, edge).x, 20.0),
        "edge walker at x {}",
        fighter(&world, edge).x
    );
    assert!(
        near(fighter(&world, wall).x, 580.0),
        "wall walker at x {}",
        fighter(&world, wall).x
    );
}

#[test]
fn speed_makes_players_forty_percent_faster() {
    let mut world = world(0);
    let id = join(&mut world, 1100.0, 1250.0);
    world.players.get_mut(&id).unwrap().speed_until = 100.0;
    steer(&world, id, walk(0.0));

    run(&mut world, 1.0);

    assert!(near(fighter(&world, id).x, 1464.0), "x {}", fighter(&world, id).x);
}

#[test]
fn bullets_stop_at_obstacles_and_expire_at_their_range() {
    let mut world = world(0);
    let walled = join(&mut world, 500.0, 500.0);
    let open = join(&mut world, 1100.0, 850.0);
    steer(&world, walled, fire());
    steer(&world, open, fire());
    run(&mut world, 0.05);
    steer(&world, walled, Input::default());
    steer(&world, open, Input::default());
    assert_eq!(world.bullets.list.len(), 2);

    run(&mut world, 0.05);
    assert_eq!(world.bullets.list.len(), 1, "the wall at x 600 should stop one bullet");
    assert_eq!(world.bullets.list[0].shooter, open);

    run(&mut world, 0.85);
    assert_eq!(
        world.bullets.list.len(),
        1,
        "the bullet expired before flying 900 units"
    );
    run(&mut world, 0.05);
    assert!(world.bullets.list.is_empty(), "the bullet flew past 900 units");
}

#[test]
fn a_faction_never_hits_itself() {
    let mut world = world(0);
    let shooter = join(&mut world, 1100.0, 850.0);
    let teammate = join(&mut world, 1300.0, 850.0);
    world.players.get_mut(&teammate).unwrap().protected_until = 0.0;
    steer(&world, shooter, fire());

    run(&mut world, 0.5);

    assert_eq!(fighter(&world, teammate).hp, MAX_HP);
}

#[test]
fn fire_rate_is_enforced() {
    for (rapid, shots) in [(false, 4), (true, 8)] {
        let mut world = world(0);
        let id = join(&mut world, 1100.0, 850.0);
        if rapid {
            world.players.get_mut(&id).unwrap().rapid_until = 100.0;
        }
        steer(&world, id, fire());

        run(&mut world, 1.0);

        assert_eq!(world.bullets.next_id, shots, "rapid fire {rapid}");
    }
}

#[test]
fn borrow_checker_blocks_hits_for_two_seconds_every_fifteen() {
    let mut world = world(0);
    let id = join(&mut world, 1500.0, 1600.0);
    run(&mut world, SPAWN_PROTECTION);
    steer(
        &world,
        id,
        Input {
            special: true,
            ..Input::default()
        },
    );
    run(&mut world, 0.05);
    assert_ne!(
        fighter(&world, id).flags(world.now) & FLAG_SHIELD,
        0,
        "the shield is up"
    );

    shoot_at(&mut world, id);
    assert_eq!(fighter(&world, id).hp, MAX_HP, "a shielded crab was hit");

    run(&mut world, SHIELD_TIME - 0.15);
    assert_eq!(
        fighter(&world, id).flags(world.now) & FLAG_SHIELD,
        0,
        "the shield outlasted 2 s"
    );
    steer(&world, id, Input::default());
    shoot_at(&mut world, id);
    assert_eq!(fighter(&world, id).hp, MAX_HP - BULLET_DAMAGE);

    steer(
        &world,
        id,
        Input {
            special: true,
            ..Input::default()
        },
    );
    run(&mut world, 15.0 - SHIELD_TIME - 0.2);
    assert_eq!(
        fighter(&world, id).flags(world.now) & FLAG_SHIELD,
        0,
        "the special came back before 15 s"
    );
    run(&mut world, 0.1);
    assert_ne!(
        fighter(&world, id).flags(world.now) & FLAG_SHIELD,
        0,
        "the special did not come back after 15 s"
    );
}

/// Fires one enemy bullet from 100 units to the right of the fighter and lets it land.
fn shoot_at(world: &mut World, id: u32) {
    let (x, y) = (fighter(world, id).x, fighter(world, id).y);
    world.bullets.spawn(ENEMY, x + 100.0, y, PI);
    run(world, 0.15);
}

#[test]
fn power_ups_last_eight_seconds_and_come_back_after_twenty() {
    let mut world = world(0);
    let id = join(&mut world, 2550.0, 1000.0);

    run(&mut world, 0.05);
    assert!(
        world.now < fighter(&world, id).speed_until,
        "standing on the power-up didn't pick it up"
    );
    assert!(!world.power_ups[0].waiting);
    world.players.get_mut(&id).unwrap().x = 2700.0;

    run(&mut world, 7.9);
    assert!(
        world.now < fighter(&world, id).speed_until - 1e-6,
        "speed wore off before 8 s"
    );
    run(&mut world, 0.1);
    assert!(
        world.now >= fighter(&world, id).speed_until - 1e-6,
        "speed lasted past 8 s"
    );

    run(&mut world, 11.9);
    assert!(!world.power_ups[0].waiting, "the power-up came back before 20 s");
    run(&mut world, 0.1);
    assert!(world.power_ups[0].waiting, "the power-up didn't come back after 20 s");
}

#[test]
fn only_odd_power_ups_belong_to_crustaceanz() {
    let world = world(0);

    assert_eq!(
        world.power_ups.iter().map(|spot| spot.id).collect::<Vec<_>>(),
        [1, 3, 5]
    );
}

#[test]
fn enemy_bullets_kill_and_players_respawn_protected() {
    let mut world = world(0);
    let id = join(&mut world, 1500.0, 1600.0);
    run(&mut world, SPAWN_PROTECTION);

    for _ in 0..5 {
        shoot_at(&mut world, id);
    }
    assert!(
        !fighter(&world, id).alive,
        "alive with {} hp after five hits",
        fighter(&world, id).hp
    );

    run(&mut world, 2.9);
    assert!(!fighter(&world, id).alive, "respawned before 3 s");
    run(&mut world, 0.1);
    let respawned = fighter(&world, id);
    assert!(respawned.alive && respawned.hp == MAX_HP && respawned.flags(world.now) & FLAG_PROTECTED != 0);

    shoot_at(&mut world, id);
    assert_eq!(fighter(&world, id).hp, MAX_HP, "hit while protected");

    run(&mut world, 1.9);
    shoot_at(&mut world, id);
    assert_eq!(
        fighter(&world, id).hp,
        MAX_HP - BULLET_DAMAGE,
        "protection lasted past 2 s"
    );
}

#[test]
fn bots_fill_the_side_and_leave_for_humans() {
    let mut world = world(3);

    let spawned = world.advance(0.05);
    assert_eq!((spawned.len(), world.count(true)), (3, 3));

    join(&mut world, 1500.0, 1600.0);
    world.advance(0.05);
    assert_eq!(world.count(true), 2);
}

#[test]
fn a_frame_lists_the_receiving_player_first_then_the_nearest() {
    let mut world = world(0);
    let far = join(&mut world, 500.0, 1600.0);
    let me = join(&mut world, 1500.0, 1600.0);
    let close = join(&mut world, 1400.0, 1600.0);
    run(&mut world, 0.05);

    let frame = world.view(me).unwrap();

    assert_eq!(
        frame.players.iter().map(|player| player.id).collect::<Vec<_>>(),
        [me, close, far]
    );
    assert_eq!((frame.special, frame.respawn, frame.power_ups.len()), (0, 0, 3));
}

#[test]
fn join_names_are_cleaned() {
    assert_eq!(clean_name("  Ferris  ").as_deref(), Some("Ferris"));
    assert_eq!(clean_name("aaaaaaaaaaaaaaaé").as_deref(), Some("aaaaaaaaaaaaaaa"));
    for unusable in [
        "",
        "   ",
        "\u{0}\u{1}",
        "sh1t head",
        "f u c k",
        "fu2ck",
        "Kevin's big dicky",
    ] {
        assert_eq!(clean_name(unusable), None, "{unusable:?}");
    }
    for ordinary in ["Push It", "Scunthorpe"] {
        assert_eq!(clean_name(ordinary).as_deref(), Some(ordinary));
    }
    assert_eq!(bot_name(super::CRUSTACEAN_BIT | 3), "Ferris #3");
}

#[test]
fn the_name_filter_agrees_with_every_repo() {
    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        offensive: bool,
    }
    #[derive(serde::Deserialize)]
    struct Vectors {
        cases: Vec<Case>,
    }

    let vectors: Vectors = serde_json::from_str(include_str!("../../protocol/vectors/names.json")).unwrap();
    for case in vectors.cases {
        assert_eq!(super::names::is_offensive(&case.name), case.offensive, "{}", case.name);
    }
}

#[test]
fn one_address_cannot_hold_more_sockets_than_its_share() {
    let limits = super::Limits {
        bots_per_side: 0,
        max_players: 10,
        max_per_address: 1,
    };
    let game = std::sync::Arc::new(super::Game::new(limits).unwrap());
    let address = std::net::IpAddr::from([203, 0, 113, 7]);

    let seat = game.admit(address);
    assert!(seat.is_some());
    assert!(game.admit(address).is_none(), "a second socket was admitted");
    assert!(
        game.admit(std::net::IpAddr::from([203, 0, 113, 8])).is_some(),
        "another address was refused"
    );

    drop(seat);
    assert!(game.admit(address).is_some(), "the address never got its socket back");
}

#[test]
fn a_long_step_cannot_carry_a_player_through_a_wall() {
    let mut world = world(0);
    let id = join(&mut world, 580.0, 500.0);
    world.players.get_mut(&id).unwrap().speed_until = 100.0;
    steer(&world, id, walk(0.0));

    world.advance(0.25);

    assert!(
        fighter(&world, id).x <= 580.0,
        "x {}, want the wall at 600 to hold",
        fighter(&world, id).x
    );
}

#[test]
fn holding_fire_through_death_does_not_burst_on_respawn() {
    let mut world = world(0);
    let id = join(&mut world, 1500.0, 1600.0);
    run(&mut world, SPAWN_PROTECTION);
    steer(&world, id, fire());
    for _ in 0..5 {
        shoot_at(&mut world, id);
    }
    run(&mut world, 3.0);
    assert!(fighter(&world, id).alive, "not respawned");

    let before = world.bullets.next_id;
    run(&mut world, 1.0);

    assert_eq!(
        world.bullets.next_id - before,
        4,
        "shots in the first second after respawn"
    );
}

// Link tests stand in for the Gopherz server: they open a session by hand, feed the world link
// ticks, and read the events it queues for the peer.

fn gopher(id: u32, x: f64, y: f64, flags: u8) -> super::Player {
    super::Player {
        id,
        x,
        y,
        angle: 0.0,
        hp: MAX_HP,
        flags,
        name: "Ada".to_owned(),
    }
}

fn tick(players: Vec<super::Player>, events: Vec<Event>) -> super::LinkTick {
    super::LinkTick {
        tick: 1,
        players,
        events,
    }
}

fn sent(world: &World, wire: fn(&Event) -> bool) -> Vec<Event> {
    world.peer.outbox.iter().filter(|event| wire(event)).cloned().collect()
}

fn frame_ids(world: &World, id: u32) -> Vec<u32> {
    let mut ids: Vec<u32> = world.view(id).unwrap().players.iter().map(|player| player.id).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn mirrors_follow_the_peers_ticks_and_leave_with_the_link() {
    let mut world = world(0);
    let me = join(&mut world, 1500.0, 1600.0);
    world.open(1);

    let posing = gopher(CRUSTACEAN_BIT | 99, 0.0, 0.0, 0);
    world.receive(tick(
        vec![gopher(1, 100.0, 100.0, 0), gopher(2, 200.0, 200.0, 0), posing],
        vec![],
    ));
    assert_eq!(
        frame_ids(&world, me),
        [1, 2, me],
        "both Gophers and no Crustacean posing as one"
    );

    world.receive(tick(vec![gopher(2, 200.0, 200.0, 0)], vec![]));
    assert_eq!(frame_ids(&world, me), [2, me], "the missing Gopher left");

    world.close_link(1);
    assert_eq!(frame_ids(&world, me), [me], "mirrors left with the link");
}

#[test]
fn peer_bullets_hurt_crustaceanz_and_report_hits_and_kills() {
    let mut world = world(0);
    let me = join(&mut world, 1500.0, 1600.0);
    run(&mut world, SPAWN_PROTECTION);
    world.open(1);
    let (x, y) = (fighter(&world, me).x, fighter(&world, me).y);

    for bullet_id in 10..15 {
        let bullet = Event::Bullet {
            bullet_id,
            shooter_id: 3,
            x: x + 100.0,
            y,
            angle: PI,
        };
        world.receive(tick(vec![], vec![bullet]));
        run(&mut world, 0.15);
    }

    let hits = sent(&world, |event| matches!(event, Event::Hit { .. }));
    assert_eq!(hits.len(), 5);
    assert_eq!(
        hits[0],
        Event::Hit {
            bullet_id: 10,
            shooter_id: 3,
            victim_id: me
        }
    );
    assert_eq!(
        sent(&world, |event| matches!(event, Event::Kill { .. })),
        [Event::Kill {
            shooter_id: 3,
            victim_id: me
        }]
    );
    assert!(!fighter(&world, me).alive);
    assert_eq!(fighter(&world, me).killer_faction, super::Faction::Gopherz);
}

#[test]
fn crustacean_bullets_pass_through_mirrors_and_go_to_the_peer() {
    let mut world = world(0);
    let shooter = join(&mut world, 1500.0, 1600.0);
    world.open(1);
    world.receive(tick(vec![gopher(1, 1650.0, 1600.0, 0)], vec![]));

    steer(&world, shooter, fire());
    run(&mut world, 0.3);

    let bullets = sent(&world, |event| matches!(event, Event::Bullet { .. }));
    assert!(
        matches!(bullets.first(), Some(Event::Bullet { bullet_id, shooter_id, .. })
            if *shooter_id == shooter && bullet_id & CRUSTACEAN_BIT != 0),
        "bullet events {bullets:?}, want the Crustacean's shots with Crustacean IDs"
    );
    assert!(sent(&world, |event| matches!(event, Event::Hit { .. })).is_empty());
    assert_eq!(
        fighter(&world, shooter).score,
        0,
        "the peer decides hits on its own players"
    );
}

#[test]
fn hits_and_kills_from_the_peer_score_for_the_crustacean() {
    let mut world = world(0);
    let shooter = join(&mut world, 1500.0, 1600.0);
    world.open(1);
    let bullet_id = world.bullets.spawn(shooter, 0.0, 0.0, 0.0);

    world.receive(tick(
        vec![],
        vec![
            Event::Hit {
                bullet_id,
                shooter_id: shooter,
                victim_id: 1,
            },
            Event::Kill {
                shooter_id: shooter,
                victim_id: 1,
            },
        ],
    ));

    assert_eq!(fighter(&world, shooter).score, 1 + 10);
    assert!(world.bullets.list.is_empty(), "the bullet that hit is gone");
}

#[test]
fn the_first_claim_on_a_crustacean_power_up_wins() {
    let mut world = world(0);
    world.open(1);
    let power_up_id = world.power_ups[0].id;

    world.receive(tick(
        vec![],
        vec![
            Event::Claim {
                power_up_id,
                player_id: 1,
            },
            Event::Claim {
                power_up_id,
                player_id: 2,
            },
        ],
    ));

    assert_eq!(
        sent(&world, |event| matches!(event, Event::Pickup { .. })),
        [Event::Pickup {
            power_up_id,
            player_id: 1
        }]
    );
    assert!(!world.power_ups[0].waiting);
}

#[test]
fn claiming_a_gopher_power_up_waits_for_its_owner() {
    let mut world = world(0);
    let (power_up_id, kind, x, y) = {
        let spot = &world.peer.power_ups[0];
        (spot.id, spot.kind, spot.x, spot.y)
    };
    let me = join(&mut world, x, y);
    world.open(1);
    let claims = |world: &World| sent(world, |event| matches!(event, Event::Claim { .. })).len();

    run(&mut world, 0.5);
    assert_eq!(claims(&world), 0, "claimed before the owner spawned it");

    world.receive(tick(vec![], vec![Event::Spawn { power_up_id }]));
    run(&mut world, 0.5);
    assert_eq!(
        sent(&world, |event| matches!(event, Event::Claim { .. })),
        [Event::Claim {
            power_up_id,
            player_id: me
        }]
    );
    run(&mut world, 1.0);
    assert_eq!(claims(&world), 2, "no second claim once the first went unanswered");

    world.receive(tick(
        vec![],
        vec![Event::Pickup {
            power_up_id,
            player_id: me,
        }],
    ));
    let until = match kind {
        PowerUpKind::Speed => fighter(&world, me).speed_until,
        PowerUpKind::Rapid => fighter(&world, me).rapid_until,
    };
    assert!(world.now < until, "the granted power-up had no effect");
    assert!(
        !world.peer.power_ups[0].waiting,
        "the power-up still shows after the owner handed it out"
    );
}

#[test]
fn opening_the_link_announces_waiting_power_ups() {
    let mut world = world(0);
    world.power_ups[0].waiting = false;
    let taken = world.power_ups[0].id;

    world.open(1);

    let spawns = sent(&world, |event| matches!(event, Event::Spawn { .. }));
    assert_eq!(spawns.len(), world.power_ups.len() - 1);
    assert!(
        spawns.iter().all(
            |event| matches!(event, Event::Spawn { power_up_id } if power_up_id % 2 == 1 && *power_up_id != taken)
        )
    );
}

#[test]
fn a_new_session_replaces_the_old_one() {
    let mut world = world(0);
    world.open(1);
    world.receive(tick(vec![gopher(1, 100.0, 100.0, 0)], vec![]));

    world.open(2);
    world.close_link(1);

    assert!(world.linked(), "closing the replaced session dropped the new one");
    assert!(world.peer.players.is_empty(), "the new session kept the old mirrors");
}

#[test]
fn bots_even_out_the_sides_across_the_link() {
    let mut world = world(2);
    join(&mut world, 1500.0, 1600.0);
    world.open(1);
    world.receive(tick(
        vec![
            gopher(1, 0.0, 0.0, FLAG_HUMAN),
            gopher(2, 0.0, 0.0, FLAG_HUMAN),
            gopher(3, 0.0, 0.0, FLAG_HUMAN),
            gopher(4, 0.0, 0.0, 0),
        ],
        vec![],
    ));

    world.advance(0.05);

    assert_eq!(
        (world.count(true), world.count(false)),
        (2, 1),
        "three a side to match three Gopher humans"
    );
}

#[test]
fn a_message_budget_allows_a_burst_then_refills_at_sixty_a_second() {
    use std::time::{Duration, Instant};

    use super::game::Budget;

    fn spend_all(budget: &mut Budget, now: Instant) -> usize {
        std::iter::from_fn(|| budget.spend(now).then_some(())).count()
    }

    let start = Instant::now();
    let mut budget = Budget::full(start);
    assert_eq!(spend_all(&mut budget, start), 200, "a full budget at once");
    assert_eq!(
        spend_all(&mut budget, start + Duration::from_secs(1)),
        60,
        "a second's refill"
    );
    assert_eq!(
        spend_all(&mut budget, start + Duration::from_secs(3600)),
        200,
        "an hour idle"
    );
}
