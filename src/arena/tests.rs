//! Engine tests. Expected numbers come from the v1 rules: radius 20, speed 260/s, bullets 900/s for
//! 900 units, 20 damage, a shot every 250 ms (125 ms with Rapid Fire), and a 15 s special cooldown.

use std::f64::consts::PI;

use super::engine::{BULLET_DAMAGE, MAX_HP, SHIELD_TIME, SPAWN_PROTECTION, TICK_RATE, World};
use super::fighter::{Fighter, bot_name, clean_name};
use super::{FLAG_PROTECTED, FLAG_SHIELD, Input, Map};

const ENEMY: u32 = 7;

fn world(bots: usize) -> World {
    World::new(Map::load().unwrap(), bots)
}

fn join(world: &mut World, x: f64, y: f64) -> u32 {
    let id = world.join("Ferris");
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
    assert_eq!(clean_name("  Ferris  "), "Ferris");
    assert_eq!(clean_name("   "), "Nameless crab");
    assert_eq!(clean_name("aaaaaaaaaaaaaaaé"), "aaaaaaaaaaaaaaa");
    assert_eq!(bot_name(super::CRUSTACEAN_BIT | 3), "Ferris #3");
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

#[test]
fn shooters_earn_a_point_per_hit_and_ten_per_kill() {
    let mut world = world(0);
    let shooter = join(&mut world, 1500.0, 1600.0);
    let mut victim = Fighter::new(ENEMY, "Ada".to_owned(), false);
    (victim.x, victim.y, victim.hp, victim.alive) = (1700.0, 1600.0, MAX_HP, true);
    world.players.insert(ENEMY, victim);
    steer(&world, shooter, fire());

    run(&mut world, 1.2);

    assert!(
        !fighter(&world, ENEMY).alive,
        "victim alive with {} hp",
        fighter(&world, ENEMY).hp
    );
    assert_eq!(fighter(&world, shooter).score, 5 + 10);
}
