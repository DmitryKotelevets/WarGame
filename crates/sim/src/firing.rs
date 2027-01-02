//! Выстрелы: кто из атакующих стреляет в этом тике и чем.
//!
//! Стреляет юнит, у которого есть цель, если она на дальности, оружие
//! заряжено, ствол (`Unit::aim`) смотрит почти на неё, её не закрывает
//! стена (`line_of_fire.rs`) и выстрел не заденет своих
//! (`friends_in_line.rs`). Кого атаковать, решает `attack.rs`, ствол
//! поворачивает `turret.rs`.
//!
//! На ходу стреляет только тот, у кого есть башня. Точность на ходу та же:
//! у пушки разброса нет вовсе.
//!
//! Пушка выпускает снаряд, дальше им занимается `shell.rs`. Он летит
//! с упреждением: туда, где цель окажется через время полёта,
//! если не изменит курс и скорость. Без упреждения едущий поперёк танк
//! не получал бы ни одного попадания.
//!
//! Навесное оружие целится так же, но снаряд летит в точку и ложится
//! с разбросом (`lobbed.rs`). На разброс тоже уходят случайные числа.
//!
//! Перезарядка (`Unit::reload_left`) идёт всегда, и на ходу тоже. У отряда
//! с потерями она дольше (`squad.rs`), но начатая от потери не меняется.
//! С выбитым орудием (`modules.rs`) юнит не стреляет.
//!
//! У винтовки снаряда нет (`shell_speed` это `None`): попадание решается
//! сразу. Это вероятность, от 1 вплотную до 1/2 на краю дальности
//! (`target_choice::closeness`), и попасть можно только в свою цель.
//! Каждый выстрел винтовки берёт из `World::rng` ровно одно число,
//! по порядку номеров юнитов: порядок это часть правил игры.

use crate::armor::{flight_to, strike};
use crate::damage::apply_hits;
use crate::event::{Hit, Shot, WorldEvent};
use crate::fixed::Fixed;
use crate::friends_in_line::{Friends, is_shot_clear_of_friends};
use crate::line_of_fire::can_fire_at;
use crate::lobbed::{Launch, launch};
use crate::rng::Rng;
use crate::shell::Shell;
use crate::spatial_grid::SpatialGrid;
use crate::squad::reload_ticks_of_unit;
use crate::target_choice::closeness;
use crate::unit::{Unit, UnitState};
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Косинус угла, при котором юнит уже может стрелять: 10°. Запас нужен,
/// потому что ствол смотрит на цель, а снаряд летит с упреждением,
/// чуть в сторону.
fn fire_cone_cos() -> Fixed {
    Fixed::from_ratio(984_808, 1_000_000)
}

/// Что вылетело из ствола.
enum Fired {
    Shell(Shell),
    /// Навесной снаряд: куда он ляжет, решит бросок.
    Lobbed(Launch),
    /// Пуля: попадёт в `hit` с вероятностью `chance`, от 0 до 1.
    Bullet {
        hit: Hit,
        chance: Fixed,
    },
}

/// Система: перезаряжает оружие и стреляет.
///
/// События ложатся так: сначала все выстрелы тика, потом попадания винтовок.
///
/// `grid` должна быть построена из нынешних позиций юнитов.
pub fn fire_weapons(world: &mut World, grid: &SpatialGrid) {
    for unit in world.units.iter_mut() {
        if unit.reload_left > 0 {
            unit.reload_left -= 1;
        }
    }

    // Сначала выстрелы всех, потом изменения: мир нельзя читать и менять
    // одновременно. Снаряды ложатся в список по порядку номеров юнитов.
    let mut shots: Vec<(Shot, Fired)> = Vec::new();
    for unit in world.units.iter() {
        if let Some(shot) = shot_of(world, grid, unit) {
            shots.push(shot);
        }
    }

    let mut hits = Vec::new();
    for (shot, fired) in shots {
        let unit = match world.units.get_mut(shot.shooter) {
            Some(unit) => unit,
            None => panic!(
                "fire_weapons: {:?} was in the world a moment ago",
                shot.shooter
            ),
        };
        unit.reload_left = reload_ticks_of_unit(&world.game_data, unit);
        world.events.push(WorldEvent::Shot(shot));
        match fired {
            Fired::Shell(shell) => world.shells.push(shell),
            Fired::Lobbed(shot) => {
                let shell = launch(&mut world.rng, &shot);
                world.shells.push(shell);
            }
            Fired::Bullet { hit, chance } => {
                if happens(&mut world.rng, chance) {
                    hits.push(hit);
                }
            }
        }
    }
    apply_hits(world, &hits);
}

/// Бросок: «да» с вероятностью `chance`. Единица это всегда «да».
fn happens(rng: &mut Rng, chance: Fixed) -> bool {
    // 32 случайных бита становятся дробной частью `Fixed`: это число
    // от 0 включительно до 1, саму единицу оно не достигает.
    let roll = Fixed::from_raw(i64::from(rng.next_u32()));
    roll < chance
}

/// Выстрел юнита в этом тике. `None`: не стреляет.
fn shot_of(world: &World, grid: &SpatialGrid, unit: &Unit) -> Option<(Shot, Fired)> {
    if unit.reload_left > 0 || !unit.is_gun_working() {
        return None;
    }
    let has_turret = world.game_data.unit_stats(unit.kind).turret.is_some();
    if !unit.path.is_empty() && !has_turret {
        return None;
    }
    let target = match unit.state {
        UnitState::Attacking { target, .. } => target,
        UnitState::Moving => unit.passing_target?,
        UnitState::Standing { .. }
        | UnitState::Returning { .. }
        | UnitState::TakingCover { .. }
        | UnitState::AttackMoving => {
            return None;
        }
    };
    let target = world.units.get(target)?;
    let weapon = world.game_data.weapon_of(unit.kind)?;

    let to_target = target.position - unit.position;
    let distance = to_target.length();
    if distance > weapon.range || distance < weapon.min_range() {
        return None;
    }
    // Цель в той же точке: направления к ней нет, ствол может
    // смотреть куда угодно.
    if let Some(direction) = to_target.normalize()
        && unit.aim.dot(direction) < fire_cone_cos()
    {
        return None;
    }
    // Цель зашла за стену, а новую юнит выберет, когда будет думать.
    if !can_fire_at(&world.map, weapon, unit.position, target.position) {
        return None;
    }
    // Гаубице важно, куда снаряд упадёт, а прямому оружию, кто стоит
    // на линии до самой цели.
    let point = match (weapon.lob, weapon.shell_speed) {
        (Some(_), Some(speed)) => lead_point(unit.position, target, speed),
        (Some(_), None) | (None, _) => target.position,
    };
    // Проверка последняя: она самая долгая.
    if !is_shot_clear_of_friends(world, grid, unit, weapon, point, Friends::All) {
        return None;
    }

    let shot = Shot {
        shooter: unit.id,
        shooter_kind: unit.kind,
        target: target.id,
        from: unit.position,
        to: target.position,
    };
    let speed = match weapon.shell_speed {
        Some(speed) => speed,
        None => {
            let flight = flight_to(unit, target);
            let hit = Hit {
                shooter: unit.id,
                target: target.id,
                position: target.position,
                flight: Some(flight),
                strike: strike(
                    &world.game_data,
                    target,
                    flight,
                    weapon.damage,
                    weapon.penetration,
                ),
            };
            let chance = closeness(distance, weapon.range);
            return Some((shot, Fired::Bullet { hit, chance }));
        }
    };

    let aim = lead_point(unit.position, target, speed);
    if let Some(lob) = weapon.lob {
        let launch = Launch {
            shooter: unit.id,
            side: unit.side,
            from: unit.position,
            aim,
            speed,
            range: weapon.range,
            damage: weapon.damage,
            penetration: weapon.penetration,
            lob,
        };
        return Some((shot, Fired::Lobbed(launch)));
    }
    let direction = match (aim - unit.position).normalize() {
        Some(direction) => direction,
        None => unit.aim,
    };
    // Снаряд летит на полторы дальности: цель может уезжать, и на самом
    // краю ему нужно догнать её. Плюс один тик вместо округления вверх.
    let flight = weapon.range * Fixed::from_ratio(3, 2) / speed;
    let ticks_left = match u32::try_from(flight.floor_to_int()) {
        Ok(ticks) => ticks + 1,
        Err(_) => panic!("shot_of: flight time {flight:?} does not fit in u32"),
    };
    let shell = Shell {
        position: unit.position,
        step: direction.scale(speed),
        side: unit.side,
        ticks_left,
        damage: weapon.damage,
        penetration: weapon.penetration,
        shooter: unit.id,
        lob: None,
    };
    Some((shot, Fired::Shell(shell)))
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
    use crate::test_maps::make_tough;
    use crate::unit::{AttackReason, Side, UnitId, UnitKind};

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

    /// Выстрелы без остальных систем тика.
    fn fire(world: &mut World) {
        let grid = SpatialGrid::build(&world.map, &world.units);
        fire_weapons(world, &grid);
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
        make_tough(&mut world);
        assert_eq!(shot_ticks(&mut world, 300), vec![0, 120, 240]);
    }

    #[test]
    fn vehicle_turns_to_the_target_before_the_first_shot() {
        // Цель ровно сбоку: 90° по 3° за тик, выстрел с 10° до цели.
        let (mut world, shooter, _) = duel(UnitKind::Vehicle, point(20, 90));
        let ticks = shot_ticks(&mut world, 60);
        assert_eq!(ticks.len(), 1);
        assert!((25..=30).contains(&ticks[0]), "{ticks:?}");
        assert!(unit(&world, shooter).aim.y > Fixed::ZERO);
        assert_eq!(unit(&world, shooter).heading, point(1, 0));
    }

    #[test]
    fn shell_starts_at_the_shooter_and_flies_one_and_a_half_ranges() {
        let (mut world, shooter, _) = duel(UnitKind::Vehicle, point(50, 60));
        fire(&mut world);
        let expected = Shell {
            position: point(20, 60),
            step: point(4, 0),
            side: Side::First,
            // 60 м по 4 м за тик и ещё один тик.
            ticks_left: 16,
            damage: 60,
            penetration: 0,
            shooter,
            lob: None,
        };
        assert_eq!(world.shells, vec![expected]);
    }

    #[test]
    fn nobody_fires_without_a_reason() {
        let fires = |change: fn(&mut World, UnitId, UnitId)| {
            let (mut world, shooter, target) = duel(UnitKind::Vehicle, point(50, 60));
            change(&mut world, shooter, target);
            fire(&mut world);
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
            world.units.get_mut(shooter).expect("есть").aim = point(0, 1);
        }));
        // На ходу стреляет только тот, у кого есть башня.
        assert!(fires(|world, shooter, _| {
            world.units.get_mut(shooter).expect("есть").path = vec![point(50, 60)];
        }));
        assert!(!fires(|world, shooter, _| {
            world.units.get_mut(shooter).expect("есть").path = vec![point(50, 60)];
            world.game_data.vehicle.turret = None;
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
    fn rifle_makes_no_shells_and_reloads() {
        let (mut world, shooter, _) = duel(UnitKind::Infantry, point(40, 60));
        for tick in 0..100 {
            world.step();
            assert!(world.shells.is_empty());
            // Перезарядка винтовки 30 тиков, первый выстрел в тике 0.
            assert_eq!(unit(&world, shooter).reload_left, 30 - tick % 30);
        }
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
