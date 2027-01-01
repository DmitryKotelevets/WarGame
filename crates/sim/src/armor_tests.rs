//! Тесты брони (шаг 8.2.1): сторона, пробитие, урон и выбор цели.
//!
//! Обычные образцовые параметры без брони, поэтому здесь мир берёт
//! `GameData::reference_with_armor`: танк 150 / 80 / 40, пушка пробивает 100, винтовка 10.
//!
//! Враги не стреляют сами: проверяется только тот, кто в них стреляет.

use crate::armor::{ArmorSide, Strike, side_hit, strike};
use crate::command::Command;
use crate::event::{Hit, WorldEvent};
use crate::fixed::Fixed;
use crate::game_data::GameData;
use crate::map::Map;
use crate::modules::Module;
use crate::shell::Shell;
use crate::spatial_grid::SpatialGrid;
use crate::stance::Stance;
use crate::target_choice::{aimed_damage, choose_target};
use crate::unit::{Side, Unit, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

fn unit(world: &World, id: UnitId) -> &Unit {
    world.units.get(id).expect("юнит никто не удалял")
}

/// Мир, где в (20, 60) стоит свой юнит вида `kind`.
fn armored_world(kind: UnitKind) -> (World, UnitId) {
    let mut world = World::with_data(0, Map::new(64, 64), GameData::reference_with_armor());
    let id = world.create_unit(point(20, 60), kind, Side::First);
    (world, id)
}

/// Вражеский танк, корпус смотрит вдоль `heading`.
fn enemy_tank(world: &mut World, at: Vec2Fixed, heading: Vec2Fixed) -> UnitId {
    let id = world.create_unit(at, UnitKind::Vehicle, Side::Second);
    let tank = world.units.get_mut(id).expect("создан");
    tank.stance = Stance::HoldFire;
    tank.heading = heading;
    tank.aim = heading;
    id
}

fn order_attack(world: &mut World, unit: UnitId, target: UnitId) {
    let units = vec![unit];
    world.schedule_command(world.tick, Command::Attack { units, target });
}

/// Делает шаги до первого попадания и отдаёт его.
fn step_until_hit(world: &mut World) -> Hit {
    for _ in 0..300 {
        world.step();
        for event in &world.events {
            match event {
                WorldEvent::Hit(hit) => return *hit,
                WorldEvent::Shot(_)
                | WorldEvent::Exploded(_)
                | WorldEvent::ModuleBroken(_)
                | WorldEvent::Died(_) => {}
            }
        }
    }
    panic!("попадания не было");
}

fn choice(world: &World, shooter: UnitId) -> Option<UnitId> {
    let grid = SpatialGrid::build(&world.map, &world.units);
    choose_target(world, &grid, &aimed_damage(world), unit(world, shooter))
}

#[test]
fn side_depends_on_the_angle_between_the_hull_and_the_flight() {
    use ArmorSide::{Front, Rear, Side};
    let heading = point(1, 0);
    // Откуда прилетело, если смотреть от юнита: вдоль x нос.
    for (from, expected) in [
        ((1, 0), Front),
        ((10, 9), Front),
        ((10, -9), Front),
        // Ровно 45°.
        ((1, 1), Front),
        ((1, -1), Front),
        ((9, 10), Side),
        ((0, 1), Side),
        ((0, -1), Side),
        ((-9, 10), Side),
        ((-1, 1), Rear),
        ((-1, -1), Rear),
        ((-10, 9), Rear),
        ((-1, 0), Rear),
    ] {
        let flight = (Vec2Fixed::ZERO - point(from.0, from.1))
            .normalize()
            .expect("не ноль");
        assert_eq!(side_hit(heading, flight), expected, "{from:?}");
    }
    // Корпус повернулся, и та же сторона мира стала бортом.
    assert_eq!(side_hit(point(0, 1), point(-1, 0)), Side);
}

#[test]
fn unpierced_armor_lets_a_tenth_through() {
    let (world, id) = armored_world(UnitKind::Vehicle);
    let hit = |flight, damage, penetration| {
        strike(
            &world.game_data,
            unit(&world, id),
            flight,
            damage,
            penetration,
        )
    };
    let front = point(-1, 0);
    let side = point(0, 1);
    let rear = point(1, 0);
    let expected = |side, is_pierced, damage| Strike {
        side,
        is_pierced,
        damage,
    };
    assert_eq!(hit(front, 60, 100), expected(ArmorSide::Front, false, 6));
    assert_eq!(hit(side, 60, 100), expected(ArmorSide::Side, true, 60));
    assert_eq!(hit(rear, 60, 100), expected(ArmorSide::Rear, true, 60));
    // Пробитие ровно с броню это пробитие.
    assert_eq!(hit(front, 60, 150), expected(ArmorSide::Front, true, 60));
    assert_eq!(hit(front, 60, 149), expected(ArmorSide::Front, false, 6));
    // Округление вниз: у винтовки не остаётся ничего.
    assert_eq!(hit(rear, 5, 10), expected(ArmorSide::Rear, false, 0));
    assert_eq!(hit(rear, 19, 10), expected(ArmorSide::Rear, false, 1));
}

#[test]
fn infantry_without_armor_takes_full_damage_from_anything() {
    let (world, id) = armored_world(UnitKind::Infantry);
    for flight in [point(1, 0), point(0, 1), point(-1, 0)] {
        let strike = strike(&world.game_data, unit(&world, id), flight, 5, 0);
        assert!(strike.is_pierced);
        assert_eq!(strike.damage, 5);
    }
}

#[test]
fn shell_meets_the_side_turned_to_it_at_the_moment_of_the_hit() {
    // Корпус к моменту попадания, сторона, урон.
    for (heading, side, damage) in [
        (point(-1, 0), ArmorSide::Front, 6),
        (point(0, 1), ArmorSide::Side, 60),
        (point(1, 0), ArmorSide::Rear, 60),
    ] {
        let (mut world, id) = armored_world(UnitKind::Vehicle);
        let target = enemy_tank(&mut world, point(50, 60), point(-1, 0));
        order_attack(&mut world, id, target);
        while world.shells.is_empty() {
            world.step();
        }
        let tank = world.units.get_mut(target).expect("есть");
        // Поворачивается корпус. Башня остаётся, и это ничего не меняет.
        tank.heading = heading;
        tank.aim = point(-1, 0);
        let hit = step_until_hit(&mut world);
        assert_eq!((hit.strike.side, hit.strike.damage), (side, damage));
        assert_eq!(unit(&world, target).health, 300 - damage);
    }
}

#[test]
fn shell_keeps_the_penetration_it_was_fired_with() {
    let (mut world, id) = armored_world(UnitKind::Vehicle);
    let target = enemy_tank(&mut world, point(50, 60), point(-1, 0));
    order_attack(&mut world, id, target);
    while world.shells.is_empty() {
        world.step();
    }
    world.game_data.weapons[1].penetration = 1000;
    assert!(!step_until_hit(&mut world).strike.is_pierced);
}

#[test]
fn new_game_data_changes_the_armor() {
    let (mut world, id) = armored_world(UnitKind::Vehicle);
    let target = enemy_tank(&mut world, point(50, 60), point(-1, 0));
    let mut thin = world.game_data.clone();
    thin.vehicle.armor.front = 100;
    world.schedule_command(world.tick, Command::SetGameData(Box::new(thin)));
    order_attack(&mut world, id, target);
    assert!(step_until_hit(&mut world).strike.is_pierced);
}

#[test]
fn tank_prefers_the_enemy_that_shows_its_side() {
    let (mut world, id) = armored_world(UnitKind::Vehicle);
    // Оба на одном расстоянии; без брони выбрали бы первого, у него
    // меньше номер.
    let front = enemy_tank(&mut world, point(50, 60), point(-1, 0));
    let side = enemy_tank(&mut world, point(20, 90), point(1, 0));
    assert_eq!(choice(&world, id), Some(side));
    world.units.get_mut(side).expect("есть").heading = point(0, -1);
    assert_eq!(choice(&world, id), Some(front));
}

#[test]
fn aimed_damage_counts_what_gets_through_the_armor() {
    let (mut world, tank) = armored_world(UnitKind::Vehicle);
    let rifleman = world.create_unit(point(20, 62), UnitKind::Infantry, Side::First);
    let target = enemy_tank(&mut world, point(45, 60), point(-1, 0));
    for shooter in [tank, rifleman] {
        world.units.get_mut(shooter).expect("есть").state = UnitState::Attacking {
            target,
            reason: crate::unit::AttackReason::Ordered,
        };
    }
    // Шестёрка от пушки, от винтовки ничего.
    assert_eq!(aimed_damage(&world), vec![0, 0, 6]);
}

#[test]
fn infantry_does_not_choose_or_chase_a_tank() {
    for stance in [Stance::Defensive, Stance::Aggressive] {
        // На дальности винтовки и чуть дальше, куда можно подъехать.
        for x in [40, 55] {
            let (mut world, id) = armored_world(UnitKind::Infantry);
            world.units.get_mut(id).expect("есть").stance = stance;
            enemy_tank(&mut world, point(x, 60), point(1, 0));
            for _ in 0..60 {
                world.step();
                let post = point(20, 60);
                assert_eq!(unit(&world, id).state, UnitState::Standing { post });
            }
        }
    }
}

#[test]
fn infantry_takes_another_infantryman_behind_a_tank() {
    let (mut world, id) = armored_world(UnitKind::Infantry);
    enemy_tank(&mut world, point(30, 60), point(1, 0));
    let rifleman = world.create_unit(point(45, 60), UnitKind::Infantry, Side::Second);
    assert_eq!(choice(&world, id), Some(rifleman));
}

#[test]
fn attack_moving_infantry_passes_a_tank_by() {
    let (mut world, id) = armored_world(UnitKind::Infantry);
    enemy_tank(&mut world, point(50, 75), point(1, 0));
    let units = vec![id];
    let target = point(90, 60);
    world.schedule_command(world.tick, Command::AttackMove { units, target });
    // 70 м по четверти метра за тик.
    for _ in 0..281 {
        world.step();
        assert_eq!(unit(&world, id).reload_left, 0);
    }
    assert_eq!(unit(&world, id).position, target);
}

#[test]
fn infantry_obeys_a_direct_order_even_if_it_is_useless() {
    let (mut world, id) = armored_world(UnitKind::Infantry);
    let target = enemy_tank(&mut world, point(25, 60), point(1, 0));
    order_attack(&mut world, id, target);
    let hit = step_until_hit(&mut world);
    assert_eq!(hit.target, target);
    assert!(!hit.strike.is_pierced);
    assert_eq!(hit.strike.damage, 0);
    for _ in 0..300 {
        world.step();
    }
    assert_eq!(unit(&world, target).health, 300);
}

#[test]
fn infantry_fires_at_a_thin_rear_only_while_it_sees_it() {
    let (mut world, id) = armored_world(UnitKind::Infantry);
    world.game_data.vehicle.armor.rear = 10;
    let target = enemy_tank(&mut world, point(40, 60), point(1, 0));
    let is_attacking = |world: &World| matches!(unit(world, id).state, UnitState::Attacking { .. });
    for _ in 0..11 {
        world.step();
    }
    assert!(is_attacking(&world));
    world.units.get_mut(target).expect("есть").heading = point(-1, 0);
    for _ in 0..11 {
        world.step();
    }
    assert!(!is_attacking(&world));
}

#[test]
fn tank_shot_from_the_side_dies_ten_times_faster() {
    let shots_to_kill = |heading| {
        let (mut world, id) = armored_world(UnitKind::Vehicle);
        world.game_data.weapons[1].reload_ticks = 10;
        let target = enemy_tank(&mut world, point(50, 60), heading);
        // Без гусеницы цель не повернётся лбом к стрелку (шаг 8.4).
        let modules = &mut world.units.get_mut(target).expect("создан").modules;
        modules.break_module(Module::Tracks, 750);
        order_attack(&mut world, id, target);
        let mut hits = 0;
        while world.units.get(target).is_some() {
            world.step();
            assert!(world.tick.raw() < 2000, "не погиб");
            for event in &world.events {
                if matches!(event, WorldEvent::Hit(_)) {
                    hits += 1;
                }
            }
        }
        hits
    };
    assert_eq!(shots_to_kill(point(0, 1)), 5);
    assert_eq!(shots_to_kill(point(-1, 0)), 50);
}

#[test]
fn tiny_rounding_does_not_move_the_border() {
    // Курс после многих поворотов отличается от точного на доли процента.
    let heading = Vec2Fixed::new(Fixed::from_ratio(99_999, 100_000), Fixed::ZERO);
    let flight = point(-1, -1).normalize().expect("не ноль");
    assert_eq!(side_hit(heading, flight), ArmorSide::Front);
}

/// Направление полёта из события. Сторона брони обязана следовать из него
/// и курса цели: по этому направлению клиент ставит отметку.
fn flight_of(world: &World, hit: &Hit) -> Vec2Fixed {
    let flight = hit.flight.expect("прямое попадание");
    let heading = unit(world, hit.target).heading;
    assert_eq!(side_hit(heading, flight), hit.strike.side);
    flight
}

#[test]
fn hit_of_a_rifle_and_a_cannon_tells_where_it_flew() {
    for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
        // Пока пушка наводится, танк доворачивает к ней лоб, поэтому
        // сторона здесь не задана: её сверяет `flight_of`.
        for heading in [point(-1, 0), point(0, 1), point(1, 0)] {
            let (mut world, id) = armored_world(kind);
            // Наискосок: 12 и 16, расстояние 20.
            let target = enemy_tank(&mut world, point(36, 72), heading);
            order_attack(&mut world, id, target);
            let hit = step_until_hit(&mut world);
            let expected = Vec2Fixed::new(Fixed::from_ratio(8, 10), Fixed::from_ratio(6, 10));
            let error = (flight_of(&world, &hit) - expected).length();
            assert!(error < Fixed::from_ratio(1, 100), "{kind:?}: {error:?}");
        }
    }
}

#[test]
fn shell_that_grazes_the_edge_still_tells_its_own_direction() {
    let (mut world, shooter) = armored_world(UnitKind::Vehicle);
    world.units.get_mut(shooter).expect("создан").stance = Stance::HoldFire;
    enemy_tank(&mut world, point(40, 60), point(-1, 0));
    // Летит в лоб, но на 0,9 в стороне от середины: круга радиуса 1
    // касается почти сбоку.
    world.shells.push(Shell {
        position: point(30, 60) + Vec2Fixed::new(Fixed::ZERO, Fixed::from_ratio(9, 10)),
        step: point(4, 0),
        side: Side::First,
        ticks_left: 10,
        damage: 60,
        penetration: 100,
        shooter,
        lob: None,
    });
    let hit = step_until_hit(&mut world);
    let touched = hit.position - point(40, 60);
    assert!(touched.y.abs() > touched.x.abs(), "касание сбоку");
    assert_eq!(flight_of(&world, &hit), point(1, 0));
    assert_eq!(hit.strike.side, ArmorSide::Front);
}
