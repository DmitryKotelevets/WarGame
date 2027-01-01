//! Снаряд: летит по прямой, пока не попадёт во врага или не кончится полёт.
//!
//! Снаряд не самонаводящийся: направление задано при выстреле
//! (`firing.rs`), и цель, свернувшая в сторону, уходит. Он не помнит, в кого
//! стреляли, и попадает в первого врага на пути.
//!
//! За тик снаряд пролетает несколько метров, больше размера юнита. Поэтому
//! проверяется весь отрезок пути за тик, а не только его конец: иначе
//! снаряд перепрыгивал бы юнитов. Юнит за тик сдвигается на долю метра,
//! и на время проверки он считается неподвижным.
//!
//! В стене и в остове прямой снаряд гаснет без урона и без события. За краем
//! карты тоже: там никого нет. Над низкой стенкой он пролетает. Свои снаряд
//! не задерживают: через них юнит просто не стреляет (`friends_in_line.rs`).
//! Высоты у полёта нет.
//!
//! Навесной снаряд (`Shell::lob`) летит в точку и по дороге никого не задевает.
//! Двигается он здесь же, а взрыв это `lobbed.rs`.
//!
//! Номера у снаряда нет: на него никто не ссылается. Попавший снаряд
//! исчезает, а урон и событие это `damage.rs`.

use crate::armor::strike;
use crate::damage::apply_hits;
use crate::event::{Exploded, Hit, WorldEvent};
use crate::fixed::Fixed;
use crate::hash::StateHasher;
use crate::lobbed::{Lob, explode};
use crate::map::Map;
use crate::spatial_grid::SpatialGrid;
use crate::straight_way::is_clear_between_ends;
use crate::unit::{Side, UNIT_RADIUS, Unit, UnitId};
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Снаряд в полёте.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shell {
    pub position: Vec2Fixed,
    /// Смещение за тик: и направление, и скорость. Ноль бывает только
    /// у навесного: стреляли в точку под собой.
    pub step: Vec2Fixed,
    /// Чей снаряд: своих он не задевает.
    pub side: Side,
    /// Сколько тиков ещё лететь. В мире лежат только снаряды, у которых
    /// он больше нуля.
    pub ticks_left: u32,
    /// Урон при попадании. Записан при выстреле: параметры оружия могут
    /// измениться, пока снаряд летит.
    pub damage: u32,
    /// Пробитие, тоже записано при выстреле.
    pub penetration: u32,
    /// Кто стрелял: для события о попадании. Сам он мог уже исчезнуть.
    pub shooter: UnitId,
    /// Летит навесом. `None`: прямой выстрел.
    pub lob: Option<Lob>,
}

/// Записывает снаряды в хеш мира: сначала их число, потом сами снаряды.
pub fn hash_shells(shells: &[Shell], hasher: &mut StateHasher) {
    let count = match u64::try_from(shells.len()) {
        Ok(count) => count,
        Err(_) => panic!("Shell: shell count does not fit in u64"),
    };
    hasher.write_u64(count);
    for shell in shells {
        // Разбор на поля целиком: новое поле без строки в хеше
        // не скомпилируется.
        let Shell {
            position,
            step,
            side,
            ticks_left,
            damage,
            penetration,
            shooter,
            lob,
        } = shell;
        hasher.write_i64(position.x.raw());
        hasher.write_i64(position.y.raw());
        hasher.write_i64(step.x.raw());
        hasher.write_i64(step.y.raw());
        side.hash_into(hasher);
        hasher.write_u32(*ticks_left);
        hasher.write_u32(*damage);
        hasher.write_u32(*penetration);
        hasher.write_u32(shooter.index);
        hasher.write_u32(shooter.generation);
        // Сначала «навесной ли», потом его поля.
        match lob {
            None => hasher.write_u8(0),
            Some(Lob {
                blast_radius,
                flight_ticks,
            }) => {
                hasher.write_u8(1);
                hasher.write_i64(blast_radius.raw());
                hasher.write_u32(*flight_ticks);
            }
        }
    }
}

/// Система: двигает снаряды на один тик. Попавшие и долетевшие исчезают.
///
/// `grid` должна быть построена из нынешних позиций юнитов.
pub fn move_shells(world: &mut World, grid: &SpatialGrid) {
    let mut flying = Vec::new();
    let mut explosions = Vec::new();
    let mut hits = Vec::new();
    for shell in &world.shells {
        if let Some(lob) = shell.lob {
            if shell.ticks_left == 1 {
                let position = shell.position + shell.step;
                explosions.push(Exploded {
                    shooter: shell.shooter,
                    position,
                    radius: lob.blast_radius,
                });
                hits.extend(explode(world, grid, shell, lob.blast_radius, position));
            } else {
                flying.push(one_step_further(shell));
            }
            continue;
        }
        if let Some((target, position)) = first_hit(world, grid, shell) {
            let unit = match world.units.get(target) {
                Some(unit) => unit,
                None => panic!("move_shells: {target:?} was in the world a moment ago"),
            };
            let flight = direction_of(shell);
            let strike = strike(
                &world.game_data,
                unit,
                flight,
                shell.damage,
                shell.penetration,
            );
            hits.push(Hit {
                shooter: shell.shooter,
                target,
                position,
                flight: Some(flight),
                strike,
            });
            continue;
        }
        if shell.ticks_left > 1 && is_step_clear(&world.map, shell) {
            flying.push(one_step_further(shell));
        }
    }
    world.shells = flying;
    // Сначала взрывы, потом попадания: кто читает события, видит причину
    // раньше следствия.
    for exploded in explosions {
        world.events.push(WorldEvent::Exploded(exploded));
    }
    apply_hits(world, &hits);
}

/// Тот же снаряд через тик полёта.
fn one_step_further(shell: &Shell) -> Shell {
    Shell {
        position: shell.position + shell.step,
        ticks_left: shell.ticks_left - 1,
        ..*shell
    }
}

/// Не врезался ли снаряд за этот тик в стену или остов и не покинул ли
/// карту.
///
/// Закрытую клетку, из которой снаряд начал тик, он проходит: там стоит
/// стрелок, под которым появился остов. В чужую закрытую клетку снаряд
/// войти не может, он погас бы в ней тиком раньше.
fn is_step_clear(map: &Map, shell: &Shell) -> bool {
    let end = shell.position + shell.step;
    let end_cell = match map.cell_at(end) {
        Some(cell) => cell,
        None => return false,
    };
    let is_end_open =
        map.is_open_to_fire(end_cell) || map.cell_at(shell.position) == Some(end_cell);
    is_end_open && is_clear_between_ends(map, shell.position, end, Map::is_open_to_fire)
}

/// Долетает ли снаряд до точки `contact`, где он коснётся врага, стоящего
/// в `target`, или по дороге есть стена.
///
/// Клетка касания не бывает закрытой, кроме клетки самого врага: под ним мог
/// появиться остов. Иначе это стена, к которой враг прижался с той стороны.
fn is_contact_clear(map: &Map, shell: &Shell, contact: Vec2Fixed, target: Vec2Fixed) -> bool {
    let contact_cell = match map.cell_at(contact) {
        Some(cell) => cell,
        None => return false,
    };
    let is_contact_open = map.is_open_to_fire(contact_cell)
        || map.cell_at(target) == Some(contact_cell)
        || map.cell_at(shell.position) == Some(contact_cell);
    is_contact_open && is_clear_between_ends(map, shell.position, contact, Map::is_open_to_fire)
}

/// Первый враг на пути снаряда за этот тик и точка касания. Если двух снаряд касается
/// одновременно, это враг с меньшим номером. `None` и тогда, когда врага
/// закрыла стена: остальные ещё дальше, за той же стеной.
fn first_hit(world: &World, grid: &SpatialGrid, shell: &Shell) -> Option<(UnitId, Vec2Fixed)> {
    // Круг, в который помещается весь отрезок вместе с юнитами, которых он
    // может коснуться. Сотая доля сверху закрывает округление длины.
    let half_step = shell.step.scale(Fixed::from_ratio(1, 2));
    let search_radius = half_step.length() + UNIT_RADIUS + Fixed::from_ratio(1, 100);

    let mut first: Option<(&Unit, Fixed)> = None;
    // Соседи идут по порядку номеров: при равенстве остаётся первый.
    for id in grid.units_in_radius(shell.position + half_step, search_radius) {
        let unit = match world.units.get(id) {
            Some(unit) => unit,
            None => panic!("first_hit: {id:?} is not in the world: the grid is stale"),
        };
        if unit.side == shell.side {
            continue;
        }
        let distance = match distance_to_circle(shell, unit.position, unit.radius) {
            Some(distance) => distance,
            None => continue,
        };
        let is_closer = match first {
            Some((_, first_distance)) => distance < first_distance,
            None => true,
        };
        if is_closer {
            first = Some((unit, distance));
        }
    }
    let (unit, distance) = first?;
    let contact = shell.position + direction_of(shell).scale(distance);
    if !is_contact_clear(&world.map, shell, contact, unit.position) {
        return None;
    }
    Some((unit.id, contact))
}

/// Куда летит снаряд: вектор длины 1.
fn direction_of(shell: &Shell) -> Vec2Fixed {
    match shell.step.normalize() {
        Some(direction) => direction,
        None => panic!("direction_of: the shell does not move: {shell:?}"),
    }
}

/// Сколько снаряд пролетит в этом тике до круга. `None`: в этом тике он
/// круга не коснётся. Касание края это попадание. Если снаряд уже внутри,
/// ответ ноль.
fn distance_to_circle(shell: &Shell, center: Vec2Fixed, radius: Fixed) -> Option<Fixed> {
    let direction = direction_of(shell);
    let to_center = center - shell.position;
    // Насколько прямая полёта проходит в стороне от центра.
    let aside = direction.perp_dot(to_center).abs();
    if aside > radius {
        return None;
    }
    // Ближайшая к центру точка прямой лежит на `along`, а внутри круга
    // прямая идёт на `half_chord` в обе стороны от неё (теорема Пифагора).
    let along = direction.dot(to_center);
    let half_chord = (radius * radius - aside * aside).sqrt();
    let enter = along - half_chord;
    let exit = along + half_chord;
    if exit < Fixed::ZERO || enter > shell.step.length() {
        return None;
    }
    Some(enter.max(Fixed::ZERO))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::UnitKind;
    use proptest::prelude::*;

    fn point(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::from_ints(x, y)
    }

    /// Снаряд первой стороны, летит вдоль x по 4 единицы за тик.
    fn shell_at(x: i32, y: i32) -> Shell {
        Shell {
            position: point(x, y),
            step: point(4, 0),
            side: Side::First,
            ticks_left: 10,
            damage: 60,
            penetration: 0,
            shooter: UnitId {
                index: 9,
                generation: 0,
            },
            lob: None,
        }
    }

    fn world_with_shell() -> World {
        let mut world = World::new(0, Map::new(64, 64));
        world.shells.push(shell_at(10, 10));
        world
    }

    fn infantry(world: &mut World, position: Vec2Fixed, side: Side) -> UnitId {
        world.create_unit(position, UnitKind::Infantry, side)
    }

    fn fly(world: &mut World) {
        let grid = SpatialGrid::build(&world.map, &world.units);
        move_shells(world, &grid);
    }

    fn hit(world: &World) -> Option<UnitId> {
        let grid = SpatialGrid::build(&world.map, &world.units);
        first_hit(world, &grid, &world.shells[0]).map(|(id, _)| id)
    }

    #[test]
    fn shell_flies_straight_and_disappears_on_time() {
        let mut world = world_with_shell();
        for tick in 1..10 {
            fly(&mut world);
            assert_eq!(world.shells.len(), 1, "тик {tick}");
            assert_eq!(world.shells[0].position, point(10 + 4 * tick, 10));
        }
        fly(&mut world);
        assert!(world.shells.is_empty());
    }

    #[test]
    fn shell_does_not_jump_over_a_unit_between_its_positions() {
        // Шаг из 10 в 14, юнит в 12: обе точки вне его круга.
        let mut world = world_with_shell();
        infantry(&mut world, point(12, 10), Side::Second);
        fly(&mut world);
        assert!(world.shells.is_empty());
    }

    #[test]
    fn touching_the_edge_is_a_hit_and_a_bit_further_is_not() {
        let mut world = world_with_shell();
        let id = infantry(&mut world, point(12, 11), Side::Second);
        assert_eq!(hit(&world), Some(id));
        world.units.get_mut(id).expect("юнит есть").position.y =
            Fixed::from_int(11) + Fixed::from_ratio(1, 1000);
        assert_eq!(hit(&world), None);
    }

    #[test]
    fn units_behind_and_ahead_of_this_tick_are_not_hit() {
        let mut world = world_with_shell();
        infantry(&mut world, point(8, 10), Side::Second);
        infantry(&mut world, point(16, 10), Side::Second);
        assert_eq!(hit(&world), None);
    }

    #[test]
    fn nearest_enemy_is_hit_first_whatever_the_order() {
        for (near_first, far_x) in [(true, 13), (false, 13)] {
            let mut world = world_with_shell();
            let near = if near_first {
                let near = infantry(&mut world, point(12, 10), Side::Second);
                infantry(&mut world, point(far_x, 10), Side::Second);
                near
            } else {
                infantry(&mut world, point(far_x, 10), Side::Second);
                infantry(&mut world, point(12, 10), Side::Second)
            };
            assert_eq!(hit(&world), Some(near));
        }
    }

    #[test]
    fn equal_distance_is_decided_by_the_number() {
        let mut world = world_with_shell();
        let first = infantry(&mut world, point(12, 11), Side::Second);
        infantry(&mut world, point(12, 9), Side::Second);
        assert_eq!(hit(&world), Some(first));
    }

    #[test]
    fn friends_do_not_stop_the_shell() {
        let mut world = world_with_shell();
        infantry(&mut world, point(12, 10), Side::First);
        let enemy = infantry(&mut world, point(17, 10), Side::Second);
        fly(&mut world);
        assert_eq!(world.shells.len(), 1);
        assert_eq!(hit(&world), Some(enemy));
    }

    proptest! {
        /// Ответ сверяется с проверкой мелкими шагами: 200 точек отрезка.
        #[test]
        fn distance_agrees_with_small_steps(
            step_x in -7000i32..=7000,
            step_y in -7000i32..=7000,
            center_x in -9000i32..=9000,
            center_y in -9000i32..=9000,
        ) {
            prop_assume!(step_x.abs() + step_y.abs() >= 1000);
            let milli = |x, y| {
                Vec2Fixed::new(Fixed::from_ratio(x, 1000), Fixed::from_ratio(y, 1000))
            };
            let shell = Shell { step: milli(step_x, step_y), ..shell_at(0, 0) };
            let center = milli(center_x, center_y);

            let mut nearest = Fixed::from_int(1000);
            for part in 0..=200 {
                let sample = shell.step.scale(Fixed::from_ratio(part, 200));
                nearest = nearest.min((sample - center).length());
            }
            // Точки стоят не реже 0,05: настоящее расстояние меньше
            // найденного не больше чем на полшага.
            let gap = Fixed::from_ratio(3, 100);
            let tiny = Fixed::from_ratio(1, 10_000);
            match distance_to_circle(&shell, center, UNIT_RADIUS) {
                Some(distance) => {
                    prop_assert!(nearest <= UNIT_RADIUS + gap);
                    // В этой точке пути снаряд на краю круга или, если он
                    // начал внутри, уже в нём.
                    let direction = shell.step.normalize().expect("шаг не ноль");
                    let entry = (direction.scale(distance) - center).length();
                    prop_assert!(entry <= UNIT_RADIUS + tiny);
                    if distance > Fixed::ZERO {
                        prop_assert!(entry >= UNIT_RADIUS - tiny);
                    }
                }
                None => prop_assert!(nearest >= UNIT_RADIUS - tiny),
            }
        }
    }
}
