//! Выстрелы: кто из атакующих стреляет в этом тике и куда летит снаряд.
//!
//! Стреляет юнит, который стоит и атакует, если цель на дальности, оружие
//! заряжено и юнит смотрит почти на цель. Кого атаковать и как к нему
//! повернуться, решает `attack.rs`.
//!
//! Снаряд летит с упреждением: туда, где цель окажется через время полёта,
//! если не изменит курс и скорость. Без упреждения едущий поперёк танк
//! не получал бы ни одного попадания.
//!
//! Перезарядка (`Unit::reload_left`) идёт всегда, и на ходу тоже.
//!
//! Оружие без снаряда (стрелковое) пока не делает ничего: шаг 7.6.

use crate::fixed::Fixed;
use crate::shell::Shell;
use crate::unit::{Unit, UnitId, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Косинус угла, при котором юнит уже может стрелять: 10°. Запас нужен,
/// потому что курс смотрит на цель, а снаряд летит с упреждением,
/// чуть в сторону. Ствол отдельно от корпуса появится в шаге 8.1.
fn fire_cone_cos() -> Fixed {
    Fixed::from_ratio(984_808, 1_000_000)
}

/// Система: перезаряжает оружие и выпускает снаряды.
pub fn fire_weapons(world: &mut World) {
    for unit in world.units.iter_mut() {
        if unit.reload_left > 0 {
            unit.reload_left -= 1;
        }
    }

    // Сначала выстрелы всех, потом изменения: мир нельзя читать и менять
    // одновременно. Снаряды ложатся в список по порядку номеров юнитов.
    let mut shots: Vec<(UnitId, Shell)> = Vec::new();
    for unit in world.units.iter() {
        if let Some(shell) = shot_of(world, unit) {
            shots.push((unit.id, shell));
        }
    }
    for (id, shell) in shots {
        let unit = match world.units.get_mut(id) {
            Some(unit) => unit,
            None => panic!("fire_weapons: {id:?} was in the world a moment ago"),
        };
        unit.reload_left = world.game_data.reload_ticks_of(unit.kind);
        world.shells.push(shell);
    }
}

/// Снаряд, который юнит выпускает в этом тике. `None`: не стреляет.
fn shot_of(world: &World, unit: &Unit) -> Option<Shell> {
    if unit.reload_left > 0 || !unit.path.is_empty() {
        return None;
    }
    let target = match unit.state {
        UnitState::Attacking { target, .. } => world.units.get(target)?,
        UnitState::Standing { .. }
        | UnitState::Moving
        | UnitState::Returning { .. }
        | UnitState::AttackMoving => return None,
    };
    let weapon = world.game_data.weapon_of(unit.kind)?;
    let speed = weapon.shell_speed?;

    let to_target = target.position - unit.position;
    if to_target.length() > weapon.range {
        return None;
    }
    // Цель в той же точке: направления к ней нет, стрелять можно любым
    // курсом.
    if let Some(direction) = to_target.normalize()
        && unit.heading.dot(direction) < fire_cone_cos()
    {
        return None;
    }

    let aim = lead_point(unit.position, target, speed);
    let direction = match (aim - unit.position).normalize() {
        Some(direction) => direction,
        None => unit.heading,
    };
    // Снаряд летит на полторы дальности: цель может уезжать, и на самом
    // краю ему нужно догнать её. Плюс один тик вместо округления вверх.
    let flight = weapon.range * Fixed::from_ratio(3, 2) / speed;
    let ticks_left = match u32::try_from(flight.floor_to_int()) {
        Ok(ticks) => ticks + 1,
        Err(_) => panic!("shot_of: flight time {flight:?} does not fit in u32"),
    };
    Some(Shell {
        position: unit.position,
        step: direction.scale(speed),
        side: unit.side,
        ticks_left,
    })
}

/// Где снаряд со скоростью `speed` встретит цель, если она не свернёт.
fn lead_point(from: Vec2Fixed, target: &Unit, speed: Fixed) -> Vec2Fixed {
    let velocity = target.heading.scale(target.speed);
    let mut point = target.position;
    // Время полёта зависит от точки встречи, а точка от времени. Начинаем
    // с нынешнего места цели и трижды уточняем: снаряд хотя бы втрое
    // быстрее обычного юнита, и ошибка каждый раз уменьшается втрое.
    for _ in 0..3 {
        let ticks = (point - from).length() / speed;
        point = target.position + velocity.scale(ticks);
    }
    point
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::map::Map;
    use crate::unit::{AttackReason, Side, UnitKind};

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    fn unit(world: &World, id: UnitId) -> &Unit {
        world.units.get(id).expect("юнит никто не удалял")
    }

    /// Мир, где стрелок вида `kind` стоит в (20, 60), смотрит вдоль x
    /// и атакует по приказу пехотинца в `target`.
    fn duel(kind: UnitKind, target: Vec2Fixed) -> (World, UnitId, UnitId) {
        let mut world = World::new(0, Map::new(64, 64));
        let shooter = world.create_unit(point(20, 60), kind, Side::First);
        let target = world.create_unit(target, UnitKind::Infantry, Side::Second);
        world.units.get_mut(shooter).expect("юнит есть").state = UnitState::Attacking {
            target,
            reason: AttackReason::Ordered,
        };
        (world, shooter, target)
    }

    /// Номера тиков из первых `count`, в которых появился снаряд.
    fn shot_ticks(world: &mut World, count: u32) -> Vec<u32> {
        let full_reload = world.game_data.reload_ticks_of(UnitKind::Vehicle);
        let mut ticks = Vec::new();
        for tick in 0..count {
            world.step();
            let has_fired = world
                .units
                .iter()
                .any(|unit| unit.kind == UnitKind::Vehicle && unit.reload_left == full_reload);
            if has_fired {
                ticks.push(tick);
            }
        }
        ticks
    }

    #[test]
    fn first_shot_is_immediate_and_the_next_ones_come_every_reload() {
        let (mut world, _, _) = duel(UnitKind::Vehicle, point(50, 60));
        assert_eq!(shot_ticks(&mut world, 300), vec![0, 120, 240]);
    }

    #[test]
    fn vehicle_turns_to_the_target_before_the_first_shot() {
        // Цель ровно сбоку: 90° по 3° за тик, выстрел с 10° до цели.
        let (mut world, shooter, _) = duel(UnitKind::Vehicle, point(20, 90));
        let ticks = shot_ticks(&mut world, 60);
        assert_eq!(ticks.len(), 1);
        assert!((25..=30).contains(&ticks[0]), "{ticks:?}");
        assert!(unit(&world, shooter).heading.y > Fixed::ZERO);
    }

    #[test]
    fn shell_starts_at_the_shooter_and_flies_one_and_a_half_ranges() {
        let (mut world, _, _) = duel(UnitKind::Vehicle, point(50, 60));
        fire_weapons(&mut world);
        let expected = Shell {
            position: point(20, 60),
            step: point(4, 0),
            side: Side::First,
            // 60 м по 4 м за тик и ещё один тик.
            ticks_left: 16,
        };
        assert_eq!(world.shells, vec![expected]);
    }

    #[test]
    fn nobody_fires_without_a_reason() {
        let fires = |change: fn(&mut World, UnitId, UnitId)| {
            let (mut world, shooter, target) = duel(UnitKind::Vehicle, point(50, 60));
            change(&mut world, shooter, target);
            fire_weapons(&mut world);
            !world.shells.is_empty()
        };
        assert!(fires(|_, _, _| {}));
        // Ровно на дальности можно, чуть дальше нельзя.
        assert!(fires(|world, _, target| {
            world.units.get_mut(target).expect("есть").position = point(60, 60);
        }));
        assert!(!fires(|world, _, target| {
            world.units.get_mut(target).expect("есть").position = point(61, 60);
        }));
        assert!(!fires(|world, shooter, _| {
            world.units.get_mut(shooter).expect("есть").heading = point(0, 1);
        }));
        assert!(!fires(|world, shooter, _| {
            world.units.get_mut(shooter).expect("есть").path = vec![point(50, 60)];
        }));
        assert!(!fires(|world, shooter, _| {
            world.units.get_mut(shooter).expect("есть").reload_left = 2;
        }));
        assert!(!fires(|world, shooter, _| {
            world.units.get_mut(shooter).expect("есть").stand_here();
        }));
        assert!(!fires(|world, _, target| {
            world.units.mark_for_removal(target);
            world.units.remove_marked();
        }));
        assert!(!fires(|world, _, _| world.game_data.vehicle.weapon = None));
        assert!(!fires(|world, _, _| {
            world.game_data.weapons[1].shell_speed = None;
        }));
    }

    #[test]
    fn infantry_has_no_shells_yet() {
        let (mut world, shooter, _) = duel(UnitKind::Infantry, point(40, 60));
        for _ in 0..100 {
            world.step();
            assert!(world.shells.is_empty());
        }
        assert_eq!(unit(&world, shooter).reload_left, 0);
    }

    #[test]
    fn weapon_reloads_on_the_move() {
        let (mut world, shooter, _) = duel(UnitKind::Vehicle, point(50, 60));
        world.step();
        assert_eq!(unit(&world, shooter).reload_left, 120);
        world.schedule_command(
            world.tick,
            Command::MoveTo {
                unit: shooter,
                target: point(20, 10),
            },
        );
        for _ in 0..50 {
            world.step();
        }
        assert!(!unit(&world, shooter).path.is_empty());
        assert_eq!(unit(&world, shooter).reload_left, 70);
    }

    /// Стрелок и цель, едущая поперёк линии огня. Первый выстрел уходит,
    /// когда цель уже набрала ход. Возвращает мир сразу после выстрела.
    fn shot_at_a_crossing_target() -> (World, UnitId) {
        let (mut world, shooter, target) = duel(UnitKind::Vehicle, point(55, 50));
        world.units.get_mut(shooter).expect("есть").reload_left = 20;
        world.schedule_command(
            world.tick,
            Command::MoveTo {
                unit: target,
                target: point(55, 100),
            },
        );
        while world.shells.is_empty() {
            world.step();
            assert!(world.tick.raw() < 100, "выстрела не было");
        }
        assert!(unit(&world, target).speed > Fixed::ZERO);
        (world, target)
    }

    /// Сколько тиков снаряд ещё пробыл в мире.
    fn flight_ticks(world: &mut World) -> u32 {
        let mut ticks = 0;
        while !world.shells.is_empty() {
            world.step();
            ticks += 1;
        }
        ticks
    }

    #[test]
    fn target_driving_straight_across_is_hit() {
        let (mut world, _) = shot_at_a_crossing_target();
        // 35 м по 4 м за тик: попадание на девятом тике, а не в конце
        // полёта на шестнадцатом.
        assert!(flight_ticks(&mut world) <= 9);
    }

    #[test]
    fn target_that_turns_back_after_the_shot_is_missed() {
        let (mut world, target) = shot_at_a_crossing_target();
        world.schedule_command(
            world.tick,
            Command::MoveTo {
                unit: target,
                target: point(55, 10),
            },
        );
        let left = world.shells[0].ticks_left;
        assert_eq!(flight_ticks(&mut world), left);
    }

    #[test]
    fn slow_shell_still_meets_a_target_driving_away_at_an_angle() {
        let (mut world, _, target) = duel(UnitKind::Vehicle, point(40, 60));
        let target = world.units.get_mut(target).expect("есть");
        target.heading = point(1, 1).normalize().expect("не ноль");
        target.speed = Fixed::from_ratio(1, 3);
        let speed = Fixed::ONE;
        let meeting = lead_point(point(20, 60), target, speed);

        // Снаряд и цель приходят в точку встречи одновременно, с точностью
        // до радиуса юнита.
        let ticks = (meeting - point(20, 60)).length() / speed;
        let target_then = target.position + target.heading.scale(target.speed * ticks);
        assert!((target_then - meeting).length() < Fixed::from_ratio(1, 2));
    }
}
