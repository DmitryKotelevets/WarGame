//! Башня: куда смотрит ствол, отдельно от корпуса.
//!
//! Направление ствола (`Unit::aim`) это вектор длины 1 в осях мира, а не
//! угол от корпуса. Поэтому поворот корпуса прицела не сбивает: башня
//! как бы стабилизирована. Угол от корпуса пришлось бы складывать с курсом
//! при каждом выстреле и поправлять при каждом повороте машины.
//!
//! У кого башни нет (`UnitStats::turret` это `None`), тот смотрит оружием
//! туда же, куда корпусом: `aim` равен курсу. Поэтому стрельба
//! (`firing.rs`) о башнях не знает и всегда проверяет `aim`.
//!
//! Кого атаковать, решает `attack.rs`.

use crate::turning::turn_towards;
use crate::unit::{Unit, UnitId, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Система: поворачивает башни на один тик. В `World::step()` идёт после
/// движения, когда курс корпуса уже окончательный, и перед выстрелами.
pub fn turn_turrets(world: &mut World) {
    // Сначала новые направления всех, потом запись: чтобы навести одного
    // юнита, нужно прочитать место другого.
    let mut aims: Vec<(UnitId, Vec2Fixed)> = Vec::new();
    for unit in world.units.iter() {
        aims.push((unit.id, next_aim(world, unit)));
    }
    for (id, aim) in aims {
        match world.units.get_mut(id) {
            Some(unit) => unit.aim = aim,
            None => panic!("turn_turrets: {id:?} was in the world a moment ago"),
        }
    }
}

/// Куда ствол юнита будет смотреть в конце этого тика.
fn next_aim(world: &World, unit: &Unit) -> Vec2Fixed {
    let turning = match world.game_data.unit_stats(unit.kind).turret {
        Some(turning) => turning,
        None => return unit.heading,
    };
    let target = match unit.state {
        // И стоящий, и едущий к цели: на дальности он выстрелит сразу.
        UnitState::Attacking { target, .. } => Some(target),
        // Стреляет по дороге; у остальных едущих цели нет.
        UnitState::Moving => unit.passing_target,
        UnitState::Standing { .. }
        | UnitState::Returning { .. }
        | UnitState::TakingCover { .. }
        | UnitState::AttackMoving => None,
    };
    let desired = match target {
        Some(target) => match world.units.get(target) {
            Some(target) => match (target.position - unit.position).normalize() {
                Some(direction) => direction,
                // Цель в той же точке: направления к ней нет.
                None => unit.aim,
            },
            // Цель погибла, а новую юнит выберет, когда будет думать.
            // Начни башня возвращаться уже сейчас, она дёргалась бы
            // между двумя целями.
            None => unit.aim,
        },
        None => unit.heading,
    };
    turn_towards(unit.aim, desired, turning)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::fixed::Fixed;
    use crate::game_data::GameData;
    use crate::map::{CellCoord, Map};
    use crate::test_maps::{disable_chase, make_tough};
    use crate::unit::{AttackReason, Side, UnitKind};
    use crate::unit_stats::Turning;

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    fn unit(world: &World, id: UnitId) -> &Unit {
        world.units.get(id).expect("юнит никто не удалял")
    }

    fn steps(world: &mut World, count: u32) {
        for _ in 0..count {
            world.step();
        }
    }

    /// Куда от юнита `from` смотреть на юнита `to`.
    fn direction(world: &World, from: UnitId, to: UnitId) -> Vec2Fixed {
        (unit(world, to).position - unit(world, from).position)
            .normalize()
            .expect("юниты в разных точках")
    }

    /// Мир, где машина стоит в (60, 60), смотрит вдоль x и по приказу
    /// атакует пехотинца в `target`. Никто не гибнет и сам не едет.
    fn duel(target: Vec2Fixed) -> (World, UnitId, UnitId) {
        let mut world = World::new(0, Map::new(64, 64));
        disable_chase(&mut world);
        let vehicle = world.create_unit(point(60, 60), UnitKind::Vehicle, Side::First);
        let target = world.create_unit(target, UnitKind::Infantry, Side::Second);
        make_tough(&mut world);
        order_attack(&mut world, vehicle, target);
        (world, vehicle, target)
    }

    fn order_attack(world: &mut World, vehicle: UnitId, target: UnitId) {
        let command = Command::Attack {
            units: vec![vehicle],
            target,
        };
        world.schedule_command(world.tick, command);
    }

    fn order_move(world: &mut World, unit: UnitId, target: Vec2Fixed) {
        world.schedule_command(world.tick, Command::MoveTo { unit, target });
    }

    /// Башня на 60° в секунду, 2° за тик: медленнее корпуса.
    fn slow_turret() -> Option<Turning> {
        Some(Turning::PerTick {
            reach_cos: Fixed::from_ratio(999_379, 1_000_000),
            step_cos: Fixed::from_ratio(999_391, 1_000_000),
            step_sin: Fixed::from_ratio(34_899, 1_000_000),
        })
    }

    #[test]
    fn turret_turns_to_the_target_and_the_hull_does_not() {
        // Цель ровно слева: 90° по 3° за тик.
        let (mut world, vehicle, _) = duel(point(60, 90));
        for tick in 1..=30 {
            world.step();
            let vehicle = unit(&world, vehicle);
            assert_eq!(vehicle.heading, point(1, 0));
            assert_eq!(vehicle.aim == point(0, 1), tick == 30, "тик {tick}");
            // Стрелять можно с 10° до цели: это 27 шагов, 81°.
            assert_eq!(vehicle.reload_left > 0, tick >= 27, "тик {tick}");
        }
    }

    #[test]
    fn turret_follows_the_target_on_the_way_and_fires_as_soon_as_in_range() {
        // Стена поперёк дороги: курс в объезд не совпадает
        // с направлением на цель.
        let mut map = Map::new(64, 64);
        for y in 20..=40 {
            map.set_passable(CellCoord { x: 15, y }, false);
        }
        let mut world = World::new(0, map);
        disable_chase(&mut world);
        let vehicle = world.create_unit(point(10, 60), UnitKind::Vehicle, Side::First);
        let target = world.create_unit(point(110, 60), UnitKind::Infantry, Side::Second);
        make_tough(&mut world);
        order_attack(&mut world, vehicle, target);

        let mut went_around = false;
        while unit(&world, vehicle).reload_left == 0 {
            world.step();
            assert!(world.tick.raw() < 1000, "выстрела не было");
            let to_target = direction(&world, vehicle, target);
            let vehicle = unit(&world, vehicle);
            assert!(vehicle.aim.dot(to_target) > Fixed::from_ratio(999, 1000));
            if vehicle.heading.dot(to_target) < Fixed::from_ratio(9, 10) {
                went_around = true;
            }
            // Первый выстрел ещё на ходу: дальность уже есть, а встанет
            // он чуть ближе.
            assert!(!vehicle.path.is_empty());
        }
        let distance = (unit(&world, target).position - unit(&world, vehicle).position).length();
        assert!(distance > Fixed::from_int(39), "{distance:?}");
        assert!(went_around);
    }

    #[test]
    fn turret_returns_to_the_hull_when_the_vehicle_is_ordered_away() {
        let (mut world, vehicle, _) = duel(point(60, 90));
        steps(&mut world, 40);
        assert_eq!(unit(&world, vehicle).aim, point(0, 1));

        order_move(&mut world, vehicle, point(110, 60));
        // Пока цель на дальности, башня смотрит на неё (стрельба на ходу,
        // `fire_on_the_move_tests.rs`), а потом возвращается.
        steps(&mut world, 1);
        assert!(unit(&world, vehicle).aim.y > Fixed::from_ratio(999, 1000));
        steps(&mut world, 180);
        let vehicle = unit(&world, vehicle);
        assert!(!vehicle.path.is_empty());
        assert_eq!(vehicle.aim, vehicle.heading);
    }

    #[test]
    fn turret_waits_when_the_target_is_gone_and_then_returns_or_takes_another() {
        for has_another_enemy in [false, true] {
            let (mut world, vehicle, target) = duel(point(60, 90));
            // Без приказа: юнит вправе выбрать другую цель сам.
            world.units.get_mut(vehicle).expect("есть").state = UnitState::Attacking {
                target,
                reason: AttackReason::OnGuard {
                    post: point(60, 60),
                },
            };
            world.commands = Default::default();
            steps(&mut world, 32);
            world.units.mark_for_removal(target);
            world.units.remove_marked();
            if has_another_enemy {
                world.create_unit(point(30, 60), UnitKind::Infantry, Side::Second);
            }

            // Думает юнит 0 в тиках, кратных десяти: до сорокового ждёт.
            while world.tick.raw() < 40 {
                world.step();
                assert_eq!(unit(&world, vehicle).aim, point(0, 1));
            }
            steps(&mut world, 1);
            assert_ne!(unit(&world, vehicle).aim, point(0, 1));
            steps(&mut world, 30);
            let expected = if has_another_enemy {
                point(-1, 0)
            } else {
                point(1, 0)
            };
            assert_eq!(unit(&world, vehicle).aim, expected);
            assert_eq!(unit(&world, vehicle).heading, point(1, 0));
        }
    }

    #[test]
    fn slow_turret_lags_behind_the_hull_and_catches_up() {
        let mut world = World::new(0, Map::new(64, 64));
        world.game_data.vehicle.turret = slow_turret();
        let vehicle = world.create_unit(point(60, 60), UnitKind::Vehicle, Side::First);
        order_move(&mut world, vehicle, point(60, 110));
        // Корпусу нужно 30 тиков, башне 45.
        steps(&mut world, 35);
        let hull = unit(&world, vehicle);
        assert!(hull.heading.y > Fixed::from_ratio(999, 1000));
        let angle_cos = hull.aim.dot(hull.heading);
        assert!(angle_cos < Fixed::from_ratio(98, 100), "{angle_cos:?}");
        steps(&mut world, 15);
        assert_eq!(unit(&world, vehicle).aim, unit(&world, vehicle).heading);
    }

    #[test]
    fn unit_without_a_turret_turns_its_hull_and_aims_along_it() {
        let (mut world, vehicle, target) = duel(point(30, 60));
        world.game_data.vehicle.turret = None;
        steps(&mut world, 10);
        assert_ne!(unit(&world, vehicle).heading, point(1, 0));
        order_move(&mut world, target, point(60, 100));
        for _ in 0..300 {
            world.step();
            for unit in world.units.iter() {
                assert_eq!(unit.aim, unit.heading);
            }
        }
        // Целится корпусом. Направление посчитано до того, как соседи
        // сдвинулись, но к концу все стоят.
        assert_eq!(
            unit(&world, vehicle).heading,
            direction(&world, vehicle, target)
        );
    }

    #[test]
    fn new_game_data_can_take_the_turret_away_and_give_it_back() {
        let (mut world, vehicle, _) = duel(point(60, 90));
        steps(&mut world, 40);
        let with_turret = world.game_data.clone();
        let mut without_turret = world.game_data.clone();
        without_turret.vehicle.turret = None;
        let set = |world: &mut World, data: GameData| {
            world.schedule_command(world.tick, Command::SetGameData(Box::new(data)));
        };

        set(&mut world, without_turret);
        steps(&mut world, 1);
        let turned = unit(&world, vehicle).heading;
        assert_ne!(turned, point(1, 0));
        assert_eq!(unit(&world, vehicle).aim, turned);

        // Башня снова есть: корпус замер, она доворачивает сама.
        set(&mut world, with_turret);
        steps(&mut world, 40);
        assert_eq!(unit(&world, vehicle).heading, turned);
        assert_eq!(unit(&world, vehicle).aim, point(0, 1));
    }
}
