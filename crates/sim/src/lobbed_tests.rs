//! Тесты навесного снаряда (шаг 8.5.1): полёт, взрыв, крыша, разброс
//! и то, как такое оружие видят выбор цели и угроза.
//!
//! Юнита с навесным оружием в образцовых параметрах нет, поэтому тесты
//! добавляют своё третьим в список и сами решают, кто его носит.

use crate::armor::{ArmorSide, expected_damage};
use crate::command::Command;
use crate::event::{Exploded, Hit, WorldEvent};
use crate::fixed::Fixed;
use crate::game_data::{GameData, LobStats, WeaponId, WeaponStats};
use crate::lobbed::{Launch, Lob, launch};
use crate::map::{CellCoord, Map};
use crate::rng::Rng;
use crate::shell::{Shell, move_shells};
use crate::spatial_grid::SpatialGrid;
use crate::stance::Stance;
use crate::target_choice::{aimed_damage, choose_target};
use crate::test_maps::disable_chase;
use crate::threat::threat_of;
use crate::unit::{Side, UnitId, UnitKind};
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Своя гаубица теста, четвёртая в списке: у образцовой есть разброс.
const HOWITZER: WeaponId = WeaponId(3);

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

/// Навесное оружие без разброса: снаряд летит 2 единицы за тик, взрыв
/// радиуса 6.
fn howitzer() -> WeaponStats {
    WeaponStats {
        range: Fixed::from_int(80),
        reload_ticks: 240,
        damage: 60,
        penetration: 50,
        shell_speed: Some(Fixed::from_int(2)),
        lob: Some(LobStats {
            blast_radius: Fixed::from_int(6),
            scatter: Fixed::ZERO,
            min_range: Fixed::ZERO,
        }),
    }
}

/// Мир 128 на 128 с бронёй, где гаубица есть в списке, но её никто не носит.
fn world_on(map: Map) -> World {
    let mut data = GameData::reference_with_armor();
    data.weapons.push(howitzer());
    let mut world = World::with_data(7, map, data);
    disable_chase(&mut world);
    world
}

fn world() -> World {
    world_on(Map::new(64, 64))
}

fn add(world: &mut World, at: Vec2Fixed, kind: UnitKind, side: Side) -> UnitId {
    let id = world.create_unit(at, kind, side);
    world.units.get_mut(id).expect("создан").stance = Stance::HoldFire;
    id
}

fn explosions(world: &World) -> Vec<Exploded> {
    let mut found = Vec::new();
    for event in &world.events {
        if let WorldEvent::Exploded(exploded) = event {
            found.push(*exploded);
        }
    }
    found
}

fn hits(world: &World) -> Vec<Hit> {
    let mut found = Vec::new();
    for event in &world.events {
        if let WorldEvent::Hit(hit) = event {
            found.push(*hit);
        }
    }
    found
}

fn deaths(world: &World) -> usize {
    let is_death = |event: &&WorldEvent| matches!(event, WorldEvent::Died(_));
    world.events.iter().filter(is_death).count()
}

/// Снаряд, который взорвётся в `at` на ближайшем тике.
fn falling_shell(at: Vec2Fixed, shooter: UnitId) -> Shell {
    Shell {
        position: at,
        step: Vec2Fixed::ZERO,
        side: Side::First,
        ticks_left: 1,
        damage: 60,
        penetration: 50,
        shooter,
        lob: Some(Lob {
            blast_radius: Fixed::from_int(6),
            flight_ticks: 1,
        }),
    }
}

/// Полёт снарядов без остальных систем: никто не сдвинется.
fn fly(world: &mut World) {
    world.events.clear();
    let grid = SpatialGrid::build(&world.map, &world.units);
    move_shells(world, &grid);
}

#[test]
fn shell_flies_over_everything_and_explodes_in_its_point() {
    let mut map = Map::new(64, 64);
    map.set_passable(CellCoord { x: 20, y: 30 }, false);
    let mut world = world_on(map);
    world.game_data.vehicle.weapon = Some(HOWITZER);
    let shooter = add(&mut world, point(20, 60), UnitKind::Vehicle, Side::First);
    let friend = add(&mut world, point(32, 60), UnitKind::Infantry, Side::First);
    let on_the_way = add(&mut world, point(50, 60), UnitKind::Infantry, Side::Second);
    let target = add(&mut world, point(80, 60), UnitKind::Infantry, Side::Second);
    let units = vec![shooter];
    world.schedule_command(world.tick, Command::Attack { units, target });

    // 60 единиц по 2 за тик. Первый шаг снаряд делает в тик выстрела.
    for tick in 1..30 {
        world.step();
        assert_eq!(world.shells.len(), 1, "тик {tick}");
        assert_eq!(world.shells[0].position, point(20 + 2 * tick, 60));
        assert!(hits(&world).is_empty() && explosions(&world).is_empty());
    }
    world.step();
    assert!(world.shells.is_empty());
    let expected = Exploded {
        shooter,
        position: point(80, 60),
        radius: Fixed::from_int(6),
    };
    assert_eq!(explosions(&world), vec![expected]);
    // Взрыв в списке раньше своего попадания.
    assert!(matches!(world.events[0], WorldEvent::Exploded(_)));
    assert!(matches!(world.events[1], WorldEvent::Hit(_)));
    let hits = hits(&world);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].target, target);
    assert!(world.units.get(target).is_none());
    assert_eq!(world.units.get(friend).expect("жив").health, 40);
    assert_eq!(world.units.get(on_the_way).expect("жив").health, 40);
}

#[test]
fn shot_at_a_moving_target_leads_it() {
    let mut world = world();
    world.game_data.vehicle.weapon = Some(HOWITZER);
    world.game_data.infantry.max_health = 1000;
    let shooter = add(&mut world, point(20, 60), UnitKind::Vehicle, Side::First);
    let target = add(&mut world, point(60, 50), UnitKind::Infantry, Side::Second);
    let goal = point(60, 110);
    let order = Command::MoveTo {
        unit: target,
        target: goal,
    };
    world.schedule_command(world.tick, order);
    let units = vec![shooter];
    world.schedule_command(world.tick, Command::Attack { units, target });
    for _ in 0..120 {
        world.step();
        if !explosions(&world).is_empty() {
            // Почти прямое попадание в того, кто едет поперёк.
            assert!(hits(&world)[0].strike.damage >= 58);
            return;
        }
    }
    panic!("взрыва не было");
}

#[test]
fn shot_at_the_point_under_the_shooter_explodes_at_once() {
    let mut world = world();
    let shooter = add(&mut world, point(20, 60), UnitKind::Vehicle, Side::First);
    let shot = launch_at(shooter, point(20, 60), point(20, 60), Fixed::from_int(6));
    let shell = launch(&mut world.rng, &shot);
    world.shells.push(shell);
    // Целый шаг вместе с проверкой инвариантов.
    world.step();
    assert_eq!(explosions(&world).len(), 1);
    assert_eq!(hits(&world)[0].target, shooter);
}

#[test]
fn damage_falls_to_a_half_at_the_edge() {
    let mut world = world();
    let center = point(60, 60);
    let middle = add(&mut world, center, UnitKind::Infantry, Side::Second);
    // Радиус юнита 1: до его края 0, 3 и 6.
    let touching = add(&mut world, point(61, 60), UnitKind::Infantry, Side::Second);
    let halfway = add(&mut world, point(60, 64), UnitKind::Infantry, Side::Second);
    let edge = add(&mut world, point(53, 60), UnitKind::Infantry, Side::Second);
    let outside = Vec2Fixed::new(
        Fixed::from_int(60),
        Fixed::from_int(53) - Fixed::from_ratio(1, 100),
    );
    add(&mut world, outside, UnitKind::Infantry, Side::Second);
    world.shells.push(falling_shell(center, middle));
    fly(&mut world);

    let mut found = Vec::new();
    for hit in hits(&world) {
        assert!(hit.strike.is_pierced);
        found.push((hit.target, hit.strike.damage));
    }
    let expected = vec![(middle, 60), (touching, 60), (halfway, 45), (edge, 30)];
    assert_eq!(found, expected);
}

#[test]
fn blast_hurts_friends_and_the_shooter_too() {
    let mut world = world();
    let shooter = add(&mut world, point(60, 60), UnitKind::Infantry, Side::First);
    let friend = add(&mut world, point(62, 60), UnitKind::Infantry, Side::First);
    let enemy = add(&mut world, point(58, 60), UnitKind::Infantry, Side::Second);
    world.shells.push(falling_shell(point(60, 60), shooter));
    fly(&mut world);
    let targets: Vec<UnitId> = hits(&world).iter().map(|hit| hit.target).collect();
    assert_eq!(targets, vec![shooter, friend, enemy]);
}

#[test]
fn two_blasts_in_one_tick_kill_once() {
    let mut world = world();
    let id = add(&mut world, point(60, 60), UnitKind::Infantry, Side::Second);
    let shell = falling_shell(point(60, 60), id);
    world.shells = vec![shell, shell];
    fly(&mut world);
    assert_eq!(explosions(&world).len(), 2);
    assert_eq!(hits(&world).len(), 2);
    assert_eq!(deaths(&world), 1);
}

#[test]
fn blast_without_victims_is_only_an_explosion() {
    let mut world = world();
    let far = add(
        &mut world,
        point(100, 100),
        UnitKind::Infantry,
        Side::Second,
    );
    world.shells.push(falling_shell(point(60, 60), far));
    fly(&mut world);
    assert_eq!(world.events.len(), 1);
    assert_eq!(explosions(&world).len(), 1);
    assert!(world.shells.is_empty());
}

#[test]
fn blast_hits_the_roof_whatever_the_heading() {
    // Крыша образцового танка 30.
    for (penetration, is_pierced, damage) in [(31, true, 60), (30, true, 60), (29, false, 6)] {
        for heading in [point(1, 0), point(-1, 0), point(0, 1)] {
            let mut world = world();
            let tank = add(&mut world, point(60, 60), UnitKind::Vehicle, Side::Second);
            world.units.get_mut(tank).expect("создан").heading = heading;
            world.shells.push(Shell {
                penetration,
                ..falling_shell(point(60, 60), tank)
            });
            fly(&mut world);
            let hit = hits(&world)[0];
            assert_eq!(hit.flight, None);
            let strike = hit.strike;
            assert_eq!(strike.side, ArmorSide::Top);
            assert_eq!(strike.is_pierced, is_pierced);
            assert_eq!(strike.damage, damage);
        }
    }
}

/// Выстрел гаубицы из `from` в `aim` с таким разбросом.
fn launch_at(shooter: UnitId, from: Vec2Fixed, aim: Vec2Fixed, scatter: Fixed) -> Launch {
    let weapon = howitzer();
    Launch {
        shooter,
        side: Side::First,
        from,
        aim,
        speed: Fixed::from_int(2),
        range: weapon.range,
        damage: weapon.damage,
        penetration: weapon.penetration,
        lob: LobStats {
            blast_radius: Fixed::from_int(6),
            scatter,
            min_range: Fixed::ZERO,
        },
    }
}

/// Насколько далеко от `aim` упали 400 снарядов.
fn misses(distance: i32, scatter: i32) -> Vec<Vec2Fixed> {
    let shooter = UnitId {
        index: 0,
        generation: 0,
    };
    let from = point(10, 10);
    let aim = point(10 + distance, 10);
    let shot = launch_at(shooter, from, aim, Fixed::from_int(scatter));
    let mut rng = Rng::new(5);
    let mut found = Vec::new();
    for _ in 0..400 {
        let shell = launch(&mut rng, &shot);
        let lob = shell.lob.expect("снаряд навесной");
        assert_eq!(shell.ticks_left, lob.flight_ticks);
        let mut landing = shell.position;
        for _ in 0..shell.ticks_left {
            landing = landing + shell.step;
        }
        found.push(landing - aim);
    }
    found
}

fn tiny() -> Fixed {
    Fixed::from_ratio(1, 10_000)
}

#[test]
fn scatter_grows_with_the_distance_and_goes_every_way() {
    // Дальность 80, разброс на ней 6.
    for (distance, limit) in [(80, 6), (40, 3)] {
        let limit = Fixed::from_int(limit);
        let found = misses(distance, 6);
        let mut quarters = [0; 4];
        let mut far = 0;
        for miss in &found {
            assert!(miss.length() <= limit + tiny(), "{miss:?}");
            let right = usize::from(miss.x > Fixed::ZERO);
            let up = usize::from(miss.y > Fixed::ZERO);
            quarters[right * 2 + up] += 1;
            if miss.length() > limit / Fixed::from_int(2) {
                far += 1;
            }
        }
        // В каждую четверть около 100, дальше половины радиуса около 300:
        // это три четверти площади круга.
        for count in quarters {
            assert!((70..=130).contains(&count), "{quarters:?}");
        }
        assert!((270..=330).contains(&far), "{far}");
    }
}

#[test]
fn no_scatter_hits_the_very_point() {
    for (distance, scatter) in [(80, 0), (0, 6), (3, 0)] {
        for miss in misses(distance, scatter) {
            assert!(miss.length() <= tiny(), "{distance}: {miss:?}");
        }
    }
}

#[test]
fn same_seed_gives_the_same_battle_and_another_seed_does_not() {
    let battle = |seed| {
        let mut world = world();
        world.rng = Rng::new(seed);
        world.game_data.vehicle.weapon = Some(HOWITZER);
        world.game_data.weapons[3].lob = Some(LobStats {
            blast_radius: Fixed::from_int(6),
            scatter: Fixed::from_int(10),
            min_range: Fixed::ZERO,
        });
        for y in [40, 60, 80] {
            world.create_unit(point(30, y), UnitKind::Vehicle, Side::First);
            world.create_unit(point(90, y), UnitKind::Vehicle, Side::Second);
        }
        let mut places = Vec::new();
        for _ in 0..600 {
            world.step();
            for exploded in explosions(&world) {
                places.push(exploded.position);
            }
        }
        (world.hash(), places)
    };
    let (hash, places) = battle(1);
    assert!(places.len() >= 6, "{}", places.len());
    assert_eq!((hash, places.clone()), battle(1));
    assert_ne!(places, battle(2).1);
}

#[test]
fn straight_gun_spends_no_random_numbers() {
    let mut world = world();
    let shooter = add(&mut world, point(20, 60), UnitKind::Vehicle, Side::First);
    let target = add(&mut world, point(50, 60), UnitKind::Infantry, Side::Second);
    let before = world.rng.state();
    let units = vec![shooter];
    world.schedule_command(world.tick, Command::Attack { units, target });
    world.step();
    assert_eq!(world.shells.len(), 1);
    assert_eq!(world.shells[0].lob, None);
    assert_eq!(world.rng.state(), before);
}

#[test]
fn target_choice_counts_the_roof() {
    let mut world = world();
    world.game_data.infantry.weapon = Some(HOWITZER);
    let shooter = add(&mut world, point(20, 60), UnitKind::Infantry, Side::First);
    let tank = add(&mut world, point(60, 60), UnitKind::Vehicle, Side::Second);
    // Танк лбом к стрелку: лоб 150, крыша 30.
    world.units.get_mut(tank).expect("создан").heading = point(-1, 0);
    let choice = |world: &World| {
        let grid = SpatialGrid::build(&world.map, &world.units);
        let unit = world.units.get(shooter).expect("жив");
        choose_target(world, &grid, &aimed_damage(world), unit)
    };
    let damage = |world: &World| {
        expected_damage(
            &world.game_data,
            &world.game_data.weapons[3],
            world.units.get(shooter).expect("жив"),
            world.units.get(tank).expect("жив"),
        )
    };
    assert_eq!(damage(&world), 60);
    assert_eq!(choice(&world), Some(tank));

    // Крышу не пробить, и десятая часть урона это ноль: не цель.
    world.game_data.weapons[3].penetration = 29;
    assert_eq!(damage(&world), 6);
    world.game_data.weapons[3].damage = 9;
    assert_eq!(choice(&world), None);
}

#[test]
fn threat_of_a_howitzer_counts_the_roof() {
    let mut world = world();
    world.game_data.infantry.weapon = Some(HOWITZER);
    let id = add(&mut world, point(60, 60), UnitKind::Infantry, Side::Second);
    // Пробивает крышу (30), но не корму (40).
    world.game_data.weapons[3].penetration = 35;
    let threat = |world: &World| {
        let enemy = world.units.get(id).expect("жив");
        threat_of(&world.game_data, UnitKind::Vehicle, enemy)
    };
    let lobbed = threat(&world);
    world.game_data.weapons[3].lob = None;
    assert!(lobbed > threat(&world));
}

#[test]
fn tank_does_not_turn_its_front_to_a_howitzer() {
    let mut world = world();
    world.game_data.infantry.weapon = Some(HOWITZER);
    let tank = add(&mut world, point(60, 60), UnitKind::Vehicle, Side::First);
    add(&mut world, point(60, 80), UnitKind::Infantry, Side::Second);
    for _ in 0..60 {
        world.step();
    }
    let unit = world.units.get(tank).expect("жив");
    assert_eq!((unit.threat, unit.heading), (None, point(1, 0)));

    // А к пушке рядом с гаубицей поворачивается.
    let gun = add(&mut world, point(60, 30), UnitKind::Vehicle, Side::Second);
    for _ in 0..60 {
        world.step();
    }
    let unit = world.units.get(tank).expect("жив");
    assert_eq!((unit.threat, unit.heading), (Some(gun), point(0, -1)));
}
