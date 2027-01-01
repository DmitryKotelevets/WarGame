//! Тесты боя у стен и остовов: кто стреляет, в кого и куда едет.
//!
//! Саму линию проверяют тесты в `line_of_fire.rs`, здесь её действие
//! на все системы боя. Стена в этих тестах стоит поперёк, на x от 40 до 42,
//! и по y занимает от 50 до 70: её можно объехать.
//!
//! В модуле только тесты, в программу он не попадает.

use crate::command::Command;
use crate::event::WorldEvent;
use crate::fixed::Fixed;
use crate::game_data::GameData;
use crate::line_of_fire::is_line_of_fire_clear;
use crate::map::{CellCoord, Map};
use crate::shell::Shell;
use crate::stance::Stance;
use crate::target_choice::THINK_PERIOD_TICKS;
use crate::test_maps::{disable_chase, make_tough};
use crate::unit::{Side, Unit, UnitId, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;

fn point(x: i32, y: i32) -> Vec2Fixed {
    Vec2Fixed::from_ints(x, y)
}

fn set_wall(world: &mut World, passable: bool) {
    for y in 25..35 {
        world.map.set_passable(CellCoord { x: 20, y }, passable);
    }
}

/// Мир 128 на 128 со стеной. Никто не гибнет и сам с места не едет.
fn walled_world() -> World {
    let mut world = World::with_data(7, Map::new(64, 64), GameData::reference_with_armor());
    set_wall(&mut world, false);
    disable_chase(&mut world);
    make_tough(&mut world);
    world
}

fn ours(world: &mut World, x: i32, y: i32, kind: UnitKind) -> UnitId {
    world.create_unit(point(x, y), kind, Side::First)
}

/// Враг, который не стреляет.
fn quiet_enemy(world: &mut World, x: i32, y: i32, kind: UnitKind) -> UnitId {
    let id = world.create_unit(point(x, y), kind, Side::Second);
    world.units.get_mut(id).expect("создан").stance = Stance::HoldFire;
    id
}

fn unit(world: &World, id: UnitId) -> &Unit {
    world.units.get(id).expect("юнит жив")
}

fn order(world: &mut World, command: Command) {
    world.schedule_command(world.tick, command);
}

/// Цели выстрелов юнита за `ticks` тиков.
fn shots(world: &mut World, shooter: UnitId, ticks: u32) -> Vec<UnitId> {
    let mut targets = Vec::new();
    for _ in 0..ticks {
        world.step();
        for event in &world.events {
            if let WorldEvent::Shot(shot) = event
                && shot.shooter == shooter
            {
                targets.push(shot.target);
            }
        }
    }
    targets
}

// --- Снаряд ---

/// Снаряд первой стороны, летит вдоль x.
fn shell(x: i32, y: i32, metres_per_tick: i32) -> Shell {
    Shell {
        position: point(x, y),
        step: point(metres_per_tick, 0),
        side: Side::First,
        ticks_left: 30,
        damage: 60,
        penetration: 100,
        shooter: UnitId {
            index: 99,
            generation: 0,
        },
        lob: None,
    }
}

/// Кого ранил этот снаряд за весь полёт и сколько тиков он летел.
fn fly(world: &mut World, shell: Shell) -> (Vec<UnitId>, u32) {
    world.shells.push(shell);
    let mut hurt = Vec::new();
    let mut ticks = 0;
    while !world.shells.is_empty() {
        world.step();
        ticks += 1;
        for event in &world.events {
            if let WorldEvent::Hit(hit) = event {
                hurt.push(hit.target);
            }
        }
    }
    (hurt, ticks)
}

#[test]
fn shell_dies_in_the_wall_at_any_speed_and_from_both_sides() {
    // 9 метров за тик: стена толщиной 2 целиком внутри одного шага.
    for speed in [1, 2, 3, 4, 9] {
        let mut world = walled_world();
        // Вплотную к стене: касается её корпусом.
        quiet_enemy(&mut world, 43, 60, UnitKind::Infantry);
        quiet_enemy(&mut world, 48, 60, UnitKind::Infantry);
        assert_eq!(fly(&mut world, shell(30, 60, speed)).0, vec![], "{speed}");

        // С другой стороны край стены x = 40 принадлежит самой стене,
        // и точка касания врага лежит ровно на нём.
        let mut world = walled_world();
        quiet_enemy(&mut world, 39, 60, UnitKind::Infantry);
        assert_eq!(fly(&mut world, shell(52, 60, -speed)).0, vec![], "{speed}");
    }
}

#[test]
fn enemy_in_front_of_the_wall_is_hit() {
    for speed in [1, 4, 9] {
        let mut world = walled_world();
        let near = quiet_enemy(&mut world, 39, 60, UnitKind::Infantry);
        quiet_enemy(&mut world, 43, 60, UnitKind::Infantry);
        let (hurt, _) = fly(&mut world, shell(30, 60, speed));
        assert_eq!(hurt, vec![near], "{speed}");
    }
}

#[test]
fn shell_disappears_beyond_the_map() {
    let mut world = walled_world();
    // До края 128 ровно 8 метров, край уже не карта.
    let (_, ticks) = fly(&mut world, shell(120, 20, 4));
    assert_eq!(ticks, 2);
}

#[test]
fn shell_leaves_the_closed_cell_of_its_shooter_and_reaches_a_target_in_one() {
    let mut world = walled_world();
    // Под стрелком и под целью остовы: клетки x 10-12 и x 20-22.
    world.map.set_passable(CellCoord { x: 5, y: 10 }, false);
    world.map.set_passable(CellCoord { x: 10, y: 10 }, false);
    let target = quiet_enemy(&mut world, 21, 21, UnitKind::Infantry);
    // Метр за тик: первый тик кончается ещё в клетке стрелка.
    world.shells.push(Shell {
        position: Vec2Fixed::new(Fixed::from_ratio(21, 2), Fixed::from_int(21)),
        ..shell(0, 0, 1)
    });
    let mut hurt = Vec::new();
    while !world.shells.is_empty() {
        world.step();
        for event in &world.events {
            if let WorldEvent::Hit(hit) = event {
                hurt.push(hit.target);
            }
        }
    }
    assert_eq!(hurt, vec![target]);
}

// --- Выстрел и выбор цели ---

#[test]
fn direct_weapons_keep_silent_behind_the_wall_and_the_howitzer_does_not() {
    for (kind, fires) in [
        (UnitKind::Infantry, false),
        (UnitKind::Vehicle, false),
        (UnitKind::Artillery, true),
    ] {
        let mut world = walled_world();
        let shooter = ours(&mut world, 28, 60, kind);
        quiet_enemy(&mut world, 54, 60, UnitKind::Infantry);
        let targets = shots(&mut world, shooter, 90);
        assert_eq!(!targets.is_empty(), fires, "{kind:?}");
        if !fires {
            let post = point(28, 60);
            assert_eq!(unit(&world, shooter).state, UnitState::Standing { post });
            assert_eq!(unit(&world, shooter).reload_left, 0);
        }
    }
}

#[test]
fn wall_that_appears_stops_the_fire_at_once_and_opens_it_again() {
    for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
        let mut world = walled_world();
        set_wall(&mut world, true);
        let shooter = ours(&mut world, 28, 60, kind);
        quiet_enemy(&mut world, 54, 60, UnitKind::Infantry);
        assert!(!shots(&mut world, shooter, 30).is_empty());
        set_wall(&mut world, false);
        // Между обдумываниями прежняя цель остаётся, но выстрела нет.
        assert_eq!(shots(&mut world, shooter, 200), vec![], "{kind:?}");
        set_wall(&mut world, true);
        assert!(!shots(&mut world, shooter, THINK_PERIOD_TICKS + 2).is_empty());
    }
}

#[test]
fn open_enemy_is_chosen_over_a_better_one_behind_the_wall() {
    let mut world = walled_world();
    let tank = ours(&mut world, 30, 60, UnitKind::Vehicle);
    // Раненая пехота рядом выгоднее далёкой целой, но она за стеной.
    let hidden = quiet_enemy(&mut world, 44, 60, UnitKind::Infantry);
    world.units.get_mut(hidden).expect("есть").health = 1;
    let open = quiet_enemy(&mut world, 30, 95, UnitKind::Infantry);
    let targets = shots(&mut world, tank, 200);
    assert!(!targets.is_empty());
    assert!(targets.iter().all(|target| *target == open));
}

#[test]
fn attack_move_passes_by_a_hidden_enemy() {
    let mut world = walled_world();
    let tank = ours(&mut world, 30, 56, UnitKind::Vehicle);
    quiet_enemy(&mut world, 52, 60, UnitKind::Infantry);
    // Вдоль стены, не доезжая до её края: врага отсюда не видно нигде.
    order(
        &mut world,
        Command::AttackMove {
            units: vec![tank],
            target: point(30, 62),
        },
    );
    assert_eq!(shots(&mut world, tank, 200), vec![]);
    assert_eq!(unit(&world, tank).position, point(30, 62));
}

// --- Приказ атаковать ---

#[test]
fn ordered_attacker_goes_around_the_wall_until_it_sees_the_target() {
    for kind in [UnitKind::Infantry, UnitKind::Vehicle] {
        let mut world = walled_world();
        let attacker = ours(&mut world, 30, 60, kind);
        let target = quiet_enemy(&mut world, 50, 60, UnitKind::Infantry);
        let units = vec![attacker];
        order(&mut world, Command::Attack { units, target });
        // Цель на дальности с самого начала, но выстрелов нет, пока не объедет.
        assert_eq!(shots(&mut world, attacker, 10), vec![], "{kind:?}");
        let targets = shots(&mut world, attacker, 600);
        assert!(!targets.is_empty(), "{kind:?}");
        assert!(targets.iter().all(|shot| *shot == target));
        let attacker = unit(&world, attacker);
        assert!(attacker.path.is_empty(), "{kind:?}: увидел и встал");
        let target = unit(&world, target).position;
        assert!(is_line_of_fire_clear(&world.map, attacker.position, target));
    }
}

#[test]
fn attack_order_is_given_up_when_there_is_no_way_to_see_the_target() {
    let mut world = walled_world();
    for y in 0..64 {
        world.map.set_passable(CellCoord { x: 20, y }, false);
    }
    let attacker = ours(&mut world, 30, 60, UnitKind::Vehicle);
    let target = quiet_enemy(&mut world, 50, 60, UnitKind::Infantry);
    let units = vec![attacker];
    order(&mut world, Command::Attack { units, target });
    assert_eq!(shots(&mut world, attacker, 60), vec![]);
    let post = point(30, 60);
    assert_eq!(unit(&world, attacker).state, UnitState::Standing { post });
}

#[test]
fn attacker_is_not_stuck_when_the_target_walks_around_the_corner() {
    let mut world = walled_world();
    let attacker = ours(&mut world, 30, 60, UnitKind::Vehicle);
    let target = quiet_enemy(&mut world, 50, 60, UnitKind::Infantry);
    let units = vec![attacker];
    order(&mut world, Command::Attack { units, target });
    // Цель ходит за углом стены туда и обратно каждые четыре секунды.
    let mut count = 0;
    for turn in 0..10 {
        let y = if turn % 2 == 0 { 74 } else { 60 };
        let walk = Command::MoveTo {
            unit: target,
            target: point(50, y),
        };
        order(&mut world, walk);
        count += shots(&mut world, attacker, 120).len();
    }
    // За 40 секунд полная скорострельность это 10 выстрелов.
    assert!(count >= 5, "выстрелов {count}");
}

// --- Погоня и угроза ---

#[test]
fn guard_does_not_leave_its_post_for_an_enemy_it_would_not_see() {
    let mut world = walled_world();
    world.game_data.defensive_chase = Fixed::from_int(10);
    let post = point(28, 60);
    let guard = ours(&mut world, 28, 60, UnitKind::Infantry);
    // Дорога до предела погони, x = 38, открыта, но дальше стена.
    quiet_enemy(&mut world, 60, 60, UnitKind::Infantry);
    for _ in 0..90 {
        world.step();
        assert_eq!(unit(&world, guard).state, UnitState::Standing { post });
    }
    // Без стены за тем же врагом он едет.
    set_wall(&mut world, true);
    shots(&mut world, guard, THINK_PERIOD_TICKS + 1);
    assert_ne!(unit(&world, guard).position, post);
}

#[test]
fn chasing_guard_does_not_stop_for_a_target_that_went_behind_the_wall() {
    let mut world = walled_world();
    world.game_data.defensive_chase = Fixed::from_int(20);
    let guard = ours(&mut world, 10, 60, UnitKind::Infantry);
    let enemy = quiet_enemy(&mut world, 54, 42, UnitKind::Infantry);
    // Не тик обдумывания: решает проверка между ними.
    shots(&mut world, guard, 63);
    assert!(!unit(&world, guard).path.is_empty(), "едет к врагу");
    world.units.get_mut(enemy).expect("есть").position = point(44, 60);
    world.step();
    let gap = unit(&world, enemy).position - unit(&world, guard).position;
    assert!(gap.length() < Fixed::from_int(28), "уже на дальности");
    assert!(!unit(&world, guard).path.is_empty(), "но ещё не видит");
}

#[test]
fn tank_does_not_face_a_threat_behind_the_wall() {
    for (has_wall, turns) in [(true, false), (false, true)] {
        let mut world = walled_world();
        set_wall(&mut world, !has_wall);
        let tank = ours(&mut world, 54, 60, UnitKind::Vehicle);
        // Враг сзади: новый танк смотрит вдоль +x.
        quiet_enemy(&mut world, 28, 60, UnitKind::Vehicle);
        shots(&mut world, tank, 60);
        assert_eq!(unit(&world, tank).threat.is_some(), turns);
        assert_eq!(unit(&world, tank).heading != point(1, 0), turns);
    }
}
