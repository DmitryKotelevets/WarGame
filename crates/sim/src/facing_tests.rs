//! Тесты заданного курса в целом мире (шаг 8.4.1).
//!
//! Мир берёт параметры с бронёй: только с ней у танка бывает угроза,
//! а она важнее курса. Враги молчат (`HoldFire`), как в `threat_tests.rs`.

use crate::command::Command;
use crate::fixed::Fixed;
use crate::game_data::GameData;
use crate::hash::WorldHash;
use crate::invariants::check_invariants;
use crate::map::Map;
use crate::modules::Module;
use crate::stance::Stance;
use crate::target_choice::THINK_PERIOD_TICKS;
use crate::test_maps::{disable_chase, make_tough};
use crate::unit::{AttackReason, Side, Unit, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;
use crate::world_dump::{unit_dump, world_dump};

/// Поворот техники на 90° по 3° за тик. Последний градус порог прощает.
const QUARTER_TURN_TICKS: u32 = 30;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

fn east() -> Vec2Fixed {
    point(1, 0)
}

fn north() -> Vec2Fixed {
    point(0, 1)
}

fn south() -> Vec2Fixed {
    point(0, -1)
}

fn unit(world: &World, id: UnitId) -> &Unit {
    world.units.get(id).expect("юнит никто не удалял")
}

fn unit_mut(world: &mut World, id: UnitId) -> &mut Unit {
    world.units.get_mut(id).expect("юнит никто не удалял")
}

fn steps(world: &mut World, count: u32) {
    for _ in 0..count {
        world.step();
    }
}

fn order(world: &mut World, command: Command) {
    world.schedule_command(world.tick, command);
}

fn face(world: &mut World, units: &[UnitId], direction: Vec2Fixed) {
    let units = units.to_vec();
    order(world, Command::Face { units, direction });
}

/// Мир, где в (60, 60) стоит свой юнит носом на восток. Никто не гибнет
/// и сам не едет.
fn world_with(kind: UnitKind) -> (World, UnitId) {
    let data = GameData::reference_with_armor();
    let mut world = World::with_data(0, Map::new(64, 64), data);
    disable_chase(&mut world);
    make_tough(&mut world);
    let id = world.create_unit(point(60, 60), kind, Side::First);
    (world, id)
}

fn quiet_enemy(world: &mut World, at: Vec2Fixed, kind: UnitKind) -> UnitId {
    let id = world.create_unit(at, kind, Side::Second);
    unit_mut(world, id).stance = Stance::HoldFire;
    id
}

#[test]
fn standing_tank_turns_in_place_on_time() {
    let (mut world, tank) = world_with(UnitKind::Vehicle);
    // Длина направления не важна.
    face(&mut world, &[tank], point(0, 7));
    let mut ticks = 0;
    while unit(&world, tank).heading != north() {
        world.step();
        ticks += 1;
        assert!(ticks <= QUARTER_TURN_TICKS, "поворот слишком долгий");
    }
    assert!(ticks >= QUARTER_TURN_TICKS - 1, "{ticks}");
    let post = point(60, 60);
    assert_eq!(unit(&world, tank).position, post);
    assert_eq!(unit(&world, tank).state, UnitState::Standing { post });
    // Дальше корпус не дрожит, а башня приходит следом.
    steps(&mut world, 60);
    assert_eq!(unit(&world, tank).heading, north());
    assert_eq!(unit(&world, tank).aim, north());
}

#[test]
fn infantry_faces_the_ordered_way_at_once() {
    let (mut world, soldier) = world_with(UnitKind::Infantry);
    face(&mut world, &[soldier], south());
    world.step();
    assert_eq!(unit(&world, soldier).heading, south());
    assert_eq!(unit(&world, soldier).aim, south());
}

#[test]
fn every_order_to_drive_takes_the_facing_to_its_end() {
    let target = point(90, 60);
    for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
        for number in 0..3 {
            let (mut world, id) = world_with(kind);
            let units = vec![id];
            let drive = match number {
                0 => Command::MoveTo { unit: id, target },
                1 => Command::MoveGroup { units, target },
                _ => Command::AttackMove { units, target },
            };
            order(&mut world, drive.clone());
            face(&mut world, &[id], north());
            // В дороге курс не мешает: юнит едет прямо на восток.
            while !unit(&world, id).path.is_empty() || world.tick.raw() == 0 {
                assert_eq!(unit(&world, id).heading, east(), "{drive:?}");
                world.step();
                assert!(world.tick.raw() < 300, "{drive:?}: не доехал");
            }
            assert_eq!(unit(&world, id).position, target);
            steps(&mut world, QUARTER_TURN_TICKS);
            assert_eq!(unit(&world, id).heading, north(), "{drive:?}");
            let post = target;
            assert_eq!(unit(&world, id).position, post);
            assert_eq!(unit(&world, id).state, UnitState::Standing { post });
        }
    }
}

#[test]
fn whole_group_ends_up_facing_the_same_way() {
    let (mut world, first) = world_with(UnitKind::Vehicle);
    let mut units = vec![first];
    for x in [64, 68, 72] {
        units.push(world.create_unit(point(x, 60), UnitKind::Vehicle, Side::First));
    }
    let target = point(70, 90);
    let group = units.clone();
    order(
        &mut world,
        Command::MoveGroup {
            units: group,
            target,
        },
    );
    face(&mut world, &units, south());
    steps(&mut world, 600);
    for id in units {
        assert!(unit(&world, id).path.is_empty());
        assert_eq!(unit(&world, id).heading, south(), "{id:?}");
    }
}

#[test]
fn new_order_forgets_the_facing_and_face_must_come_after_it() {
    let (mut world, tank) = world_with(UnitKind::Vehicle);
    let target = quiet_enemy(&mut world, point(110, 110), UnitKind::Infantry);
    let units = vec![tank];
    let orders = [
        Command::MoveTo {
            unit: tank,
            target: point(70, 60),
        },
        Command::MoveGroup {
            units: units.clone(),
            target: point(70, 60),
        },
        Command::AttackMove {
            units: units.clone(),
            target: point(70, 60),
        },
        Command::Attack { units, target },
    ];
    for new_order in orders {
        // Курс до приказа пропал.
        face(&mut world, &[tank], north());
        order(&mut world, new_order.clone());
        world.step();
        assert_eq!(unit(&world, tank).facing, None, "{new_order:?}");
        // Курс после приказа остался.
        order(&mut world, new_order.clone());
        face(&mut world, &[tank], north());
        world.step();
        assert_eq!(unit(&world, tank).facing, Some(north()), "{new_order:?}");
    }
}

#[test]
fn swapping_places_in_a_group_keeps_the_facing() {
    let (mut world, stander) = world_with(UnitKind::Vehicle);
    // Вплотную: издали едущий просто объехал бы стоящего.
    let mover = world.create_unit(point(58, 60), UnitKind::Vehicle, Side::First);
    for id in [stander, mover] {
        unit_mut(&mut world, id).group_order = Some(0);
    }
    unit_mut(&mut world, mover).drive_along(vec![point(64, 60)]);
    face(&mut world, &[stander, mover], north());
    steps(&mut world, 400);
    // Поменялись: дальнее место досталось стоявшему.
    assert_eq!(unit(&world, stander).position, point(64, 60));
    assert_eq!(unit(&world, mover).position, point(60, 60));
    for id in [stander, mover] {
        assert_eq!(unit(&world, id).heading, north());
    }
}

#[test]
fn threat_is_more_important_and_then_the_tank_turns_back() {
    let (mut world, tank) = world_with(UnitKind::Vehicle);
    let enemy = quiet_enemy(&mut world, point(60, 90), UnitKind::Vehicle);
    face(&mut world, &[tank], east());
    steps(&mut world, 2 * QUARTER_TURN_TICKS);
    assert_eq!(unit(&world, tank).threat, Some(enemy));
    assert_eq!(unit(&world, tank).heading, north());

    // Враг уехал далеко.
    let away = point(60, 120);
    unit_mut(&mut world, enemy).position = away;
    unit_mut(&mut world, enemy).state = UnitState::Standing { post: away };
    steps(&mut world, 2 * QUARTER_TURN_TICKS);
    assert_eq!(unit(&world, tank).threat, None);
    assert_eq!(unit(&world, tank).heading, east());
}

#[test]
fn hull_waits_for_the_next_thought_when_the_threat_dies() {
    let (mut world, tank) = world_with(UnitKind::Vehicle);
    let enemy = quiet_enemy(&mut world, point(60, 90), UnitKind::Vehicle);
    face(&mut world, &[tank], east());
    // На тик позже кратного десяти: до следующего обдумывания ещё далеко.
    steps(&mut world, 2 * QUARTER_TURN_TICKS + 1);
    assert_eq!(unit(&world, tank).heading, north());

    unit_mut(&mut world, enemy).health = 0;
    world.units.mark_for_removal(enemy);
    world.units.remove_marked();
    let mut waited = 0;
    while unit(&world, tank).threat.is_some() {
        assert_eq!(unit(&world, tank).heading, north());
        world.step();
        waited += 1;
        assert!(waited <= THINK_PERIOD_TICKS);
    }
    // Тест не пустой: хотя бы тик корпус ждал.
    assert!(waited >= 2, "{waited}");
    steps(&mut world, QUARTER_TURN_TICKS);
    assert_eq!(unit(&world, tank).heading, east());
}

#[test]
fn tank_faces_the_ordered_way_while_its_turret_fights() {
    let (mut world, tank) = world_with(UnitKind::Vehicle);
    // Пехота танку не угроза, но цель.
    let target = quiet_enemy(&mut world, point(60, 90), UnitKind::Infantry);
    face(&mut world, &[tank], south());
    steps(&mut world, 120);
    let post = point(60, 60);
    let reason = AttackReason::OnGuard { post };
    let state = UnitState::Attacking { target, reason };
    assert_eq!(unit(&world, tank).state, state);
    assert_eq!(unit(&world, tank).heading, south());
    assert_eq!(unit(&world, tank).aim, north());
}

#[test]
fn unit_without_a_turret_aims_first_and_turns_back_after_the_fight() {
    let (mut world, soldier) = world_with(UnitKind::Infantry);
    let enemy = quiet_enemy(&mut world, point(60, 80), UnitKind::Infantry);
    face(&mut world, &[soldier], south());
    steps(&mut world, 2 * THINK_PERIOD_TICKS);
    for _ in 0..60 {
        world.step();
        assert_eq!(unit(&world, soldier).heading, north());
    }
    unit_mut(&mut world, enemy).position = point(60, 120);
    unit_mut(&mut world, enemy).state = UnitState::Standing {
        post: point(60, 120),
    };
    steps(&mut world, 2 * THINK_PERIOD_TICKS);
    assert_eq!(unit(&world, soldier).heading, south());
}

#[test]
fn stop_to_fight_on_an_attack_move_is_not_an_arrival() {
    let (mut world, tank) = world_with(UnitKind::Vehicle);
    let goal = point(110, 60);
    quiet_enemy(&mut world, point(100, 60), UnitKind::Infantry);
    let units = vec![tank];
    order(
        &mut world,
        Command::AttackMove {
            units,
            target: goal,
        },
    );
    face(&mut world, &[tank], north());
    steps(&mut world, 120);
    match unit(&world, tank).state {
        UnitState::Attacking { reason, .. } => {
            assert_eq!(reason, AttackReason::OnTheMove { goal });
        }
        other => panic!("танк должен был встать ради врага: {other:?}"),
    }
    assert_eq!(unit(&world, tank).heading, east());
}

#[test]
fn ordered_attack_keeps_the_hull_until_the_target_is_gone() {
    let (mut world, tank) = world_with(UnitKind::Vehicle);
    let target = quiet_enemy(&mut world, point(90, 60), UnitKind::Infantry);
    let units = vec![tank];
    order(&mut world, Command::Attack { units, target });
    face(&mut world, &[tank], north());
    steps(&mut world, 60);
    assert_eq!(unit(&world, tank).heading, east());

    world.units.mark_for_removal(target);
    world.units.remove_marked();
    steps(&mut world, 1 + QUARTER_TURN_TICKS);
    assert_eq!(unit(&world, tank).heading, north());
}

#[test]
fn facing_does_not_disturb_a_chase() {
    let (mut world, tank) = world_with(UnitKind::Vehicle);
    world.game_data.defensive_chase = Fixed::from_int(15);
    // На пять метров дальше пушки.
    let target = quiet_enemy(&mut world, point(105, 60), UnitKind::Infantry);
    face(&mut world, &[tank], north());
    let mut driving_ticks = 0;
    for _ in 0..200 {
        world.step();
        let tank = unit(&world, tank);
        if tank.speed > Fixed::ZERO {
            driving_ticks += 1;
            // Ровно на восток: курс не дёргает корпус и на один шаг.
            assert_eq!(tank.heading, east());
        }
    }
    assert!(driving_ticks > 10, "{driving_ticks}");
    // Подъехал, встал и стреляет, а корпус повёрнут по курсу.
    match unit(&world, tank).state {
        UnitState::Attacking { target: enemy, .. } => assert_eq!(enemy, target),
        other => panic!("танк должен стрелять: {other:?}"),
    }
    assert_eq!(unit(&world, tank).heading, north());
}

#[test]
fn tank_without_a_track_turns_only_after_the_repair() {
    let (mut world, tank) = world_with(UnitKind::Vehicle);
    unit_mut(&mut world, tank)
        .modules
        .break_module(Module::Tracks, 50);
    face(&mut world, &[tank], north());
    steps(&mut world, 49);
    assert_eq!(unit(&world, tank).heading, east());
    steps(&mut world, 1 + QUARTER_TURN_TICKS);
    assert_eq!(unit(&world, tank).heading, north());
}

#[test]
fn displaced_unit_returns_to_its_post_and_to_its_facing() {
    for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
        let (mut world, id) = world_with(kind);
        face(&mut world, &[id], north());
        steps(&mut world, QUARTER_TURN_TICKS);
        unit_mut(&mut world, id).position = point(55, 60);
        steps(&mut world, 1);
        let post = point(60, 60);
        assert_eq!(unit(&world, id).state, UnitState::Returning { post });
        steps(&mut world, 150);
        assert_eq!(unit(&world, id).position, post);
        assert_eq!(unit(&world, id).heading, north(), "{kind:?}");
    }
}

#[test]
fn zero_direction_and_dead_units_are_skipped() {
    let (mut world, tank) = world_with(UnitKind::Vehicle);
    face(&mut world, &[tank], north());
    world.step();
    // Нулевое направление прежний курс не трогает. Слишком короткое тоже:
    // после деления на длину оно вышло бы грубым.
    let tiny = Vec2Fixed::new(Fixed::from_raw(1), Fixed::from_raw(-1));
    face(&mut world, &[tank], point(0, 0));
    face(&mut world, &[tank], tiny);
    world.step();
    assert_eq!(unit(&world, tank).facing, Some(north()));

    let dead = UnitId {
        index: tank.index,
        generation: tank.generation + 1,
    };
    face(&mut world, &[dead, tank, tank], south());
    world.step();
    assert_eq!(unit(&world, tank).facing, Some(south()));
}

#[test]
fn hash_and_dumps_depend_on_the_facing() {
    let (mut world, tank) = world_with(UnitKind::Vehicle);
    assert!(!unit_dump(&world, unit(&world, tank)).contains("facing"));
    let mut hashes: Vec<WorldHash> = vec![world.hash()];
    for facing in [north(), south(), east()] {
        unit_mut(&mut world, tank).facing = Some(facing);
        hashes.push(world.hash());
    }
    let dump = unit_dump(&world, unit(&world, tank));
    assert!(
        dump.contains("\nordered facing (1.0000, 0.0000)\n"),
        "{dump}"
    );

    // Команда в очереди: и юниты, и направление.
    for (units, direction) in [
        (vec![], north()),
        (vec![tank], north()),
        (vec![tank], south()),
    ] {
        let (mut world, _) = world_with(UnitKind::Vehicle);
        order(&mut world, Command::Face { units, direction });
        hashes.push(world.hash());
    }
    for (index, hash) in hashes.iter().enumerate() {
        assert!(!hashes[..index].contains(hash), "хеш {index} повторился");
    }

    face(&mut world, &[tank], north());
    let dump = world_dump(&world);
    let line = "  tick 0: face (0.0000, 1.0000) for a group of 1\n";
    assert!(dump.contains(line), "{dump}");
    let dump = unit_dump(&world, unit(&world, tank));
    let line = "commands 1\n  tick 0: face (0.0000, 1.0000)\n";
    assert!(dump.contains(line), "{dump}");
}

#[test]
#[should_panic(expected = "ordered facing is not a unit vector")]
fn long_facing_breaks_the_invariants() {
    let (mut world, tank) = world_with(UnitKind::Vehicle);
    unit_mut(&mut world, tank).facing = Some(point(0, 7));
    check_invariants(&world);
}
