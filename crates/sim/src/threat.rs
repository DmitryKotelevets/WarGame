//! Угроза: насколько враг опасен и к кому танку стоять лбом.
//!
//! Насколько враг опасен, говорит `threat_of`: 1 плюс урон его оружия
//! в секунду. Этим же числом пользуется выбор цели (`target_choice.rs`).
//! Отряд с потерями стреляет реже (`squad.rs`), и опасен он меньше.
//! Две поправки:
//! - урон считается по самой слабой стороне того, кому грозят, а не по той,
//!   которой он сейчас повёрнут. Иначе танк, вставший лбом к одному врагу,
//!   тут же счёл бы опаснее другого и крутился бы между ними вечно;
//! - враг с выбитым орудием урона не даёт, пока его не починят.
//!
//! Стоящий танк поворачивает корпус к главной угрозе: у кого больше
//! `угроза * близость` среди тех, кто достаёт до него своим оружием. Место,
//! приказ и цель при этом не меняются, башня может бить другого. Режим юнита
//! тоже не важен: поворот это не езда и не огонь.
//!
//! Враг не в счёт, если лоб от него не спасает: урон в лоб такой же, как
//! в слабую сторону. Или если между ними стена (`line_of_fire.rs`): выстрелить
//! он не может. Поэтому пехота и техника без брони к угрозе
//! не поворачиваются никогда.
//!
//! Угрозу танк выбирает раз в несколько тиков, как цель, а поворачивается
//! каждый тик. Поэтому выбранный враг хранится в `Unit::threat`.
//! Угрозы не стало: корпус возвращается к заданному курсу (`facing.rs`),
//! а если он не задан, остаётся как стоял.

use crate::TICKS_PER_SECOND;
use crate::armor::damage_through;
use crate::facing::wanted_facing;
use crate::fixed::Fixed;
use crate::game_data::GameData;
use crate::line_of_fire::can_fire_at;
use crate::spatial_grid::SpatialGrid;
use crate::squad::reload_ticks_of_unit;
use crate::target_choice::{capped_ratio, closeness, is_thinking};
use crate::turning::turn_towards;
use crate::unit::{Unit, UnitId, UnitKind};
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Насколько `enemy` опасен для юнита вида `kind`. Не меньше единицы.
pub fn threat_of(game_data: &GameData, kind: UnitKind, enemy: &Unit) -> Fixed {
    let weapon = match game_data.weapon_of(enemy.kind) {
        Some(weapon) if enemy.is_gun_working() => weapon,
        Some(_) | None => return Fixed::ONE,
    };
    let armor = game_data.unit_stats(kind).armor;
    let armor = match weapon.lob {
        // Навесной снаряд бьёт только в крышу.
        Some(_) => armor.top,
        None => armor.weakest(),
    };
    let damage = damage_through(armor, weapon.damage, weapon.penetration);
    let damage_per_second = capped_ratio(
        u64::from(damage) * u64::from(TICKS_PER_SECOND),
        u64::from(reload_ticks_of_unit(game_data, enemy)),
        10_000,
    );
    Fixed::ONE + damage_per_second
}

/// Система: стоящие танки поворачиваются лбом к главной угрозе, а все, кому
/// никто не грозит, к заданному курсу (`facing.rs`). В `World::step()` идёт
/// после движения и перед башнями.
///
/// `grid` должна быть построена из нынешних позиций юнитов.
pub fn face_threats(world: &mut World, grid: &SpatialGrid) {
    let waiting = world.path_queue.waiting_units();
    let search_radius = longest_range(&world.game_data);

    // Сначала решения для всех, потом запись: чтобы повернуть одного юнита,
    // нужно прочитать место другого.
    let mut decisions: Vec<(UnitId, Option<UnitId>, Vec2Fixed)> = Vec::new();
    for unit in world.units.iter() {
        let threat = if !may_face_threats(&world.game_data, unit) || waiting.contains(&unit.id) {
            None
        } else if is_thinking(world.tick, unit.id) {
            choose_threat(world, grid, search_radius, unit)
        } else {
            unit.threat
        };
        decisions.push((unit.id, threat, next_heading(world, unit, threat)));
    }
    for (id, threat, heading) in decisions {
        match world.units.get_mut(id) {
            Some(unit) => {
                unit.threat = threat;
                unit.heading = heading;
            }
            None => panic!("face_threats: {id:?} was in the world a moment ago"),
        }
    }
}

/// Может ли юнит поворачиваться к угрозе: стоит, гусеница цела, есть башня.
/// Без башни корпусом целятся (`attack.rs`), и двух хозяев у курса быть
/// не должно.
fn may_face_threats(game_data: &GameData, unit: &Unit) -> bool {
    unit.path.is_empty() && unit.can_drive() && game_data.unit_stats(unit.kind).turret.is_some()
}

/// Самая большая дальность среди оружия, от которого спасает лоб: дальше
/// искать врагов незачем. Навесное сюда не входит: оно бьёт в крышу.
fn longest_range(game_data: &GameData) -> Fixed {
    let mut longest = Fixed::ZERO;
    for weapon in &game_data.weapons {
        if weapon.lob.is_none() {
            longest = longest.max(weapon.range);
        }
    }
    longest
}

/// Главная угроза для юнита. При равенстве меньший номер.
fn choose_threat(
    world: &World,
    grid: &SpatialGrid,
    search_radius: Fixed,
    unit: &Unit,
) -> Option<UnitId> {
    let armor = world.game_data.unit_stats(unit.kind).armor;
    // Лоб не крепче других сторон: поворачиваться незачем. Поиск соседей
    // дорогой, поэтому проверка стоит раньше него.
    if armor.front <= armor.weakest() {
        return None;
    }

    let mut best: Option<(UnitId, Fixed)> = None;
    // Соседи идут по порядку номеров: при равенстве остаётся первый.
    for id in grid.units_in_radius(unit.position, search_radius) {
        let enemy = match world.units.get(id) {
            Some(enemy) => enemy,
            None => panic!("choose_threat: {id:?} is not in the world: the grid is stale"),
        };
        if enemy.side == unit.side || !enemy.is_gun_working() {
            continue;
        }
        let weapon = match world.game_data.weapon_of(enemy.kind) {
            Some(weapon) => weapon,
            None => continue,
        };
        // Крыша одинаково открыта с любой стороны: лоб от навеса не спасает.
        if weapon.lob.is_some() {
            continue;
        }
        let distance = (enemy.position - unit.position).length();
        if distance > weapon.range {
            continue;
        }
        let in_front = damage_through(armor.front, weapon.damage, weapon.penetration);
        let in_weakest = damage_through(armor.weakest(), weapon.damage, weapon.penetration);
        if in_front >= in_weakest {
            continue;
        }

        let mut danger =
            threat_of(&world.game_data, unit.kind, enemy) * closeness(distance, weapon.range);
        // Как у цели: иначе танк метался бы между почти равными.
        if unit.threat == Some(id) {
            danger = danger * Fixed::from_ratio(5, 4);
        }
        let is_worse = match best {
            Some((_, best_danger)) => danger > best_danger,
            None => true,
        };
        // Линия огня проверяется последней: это самая долгая проверка.
        if is_worse && can_fire_at(&world.map, weapon, enemy.position, unit.position) {
            best = Some((id, danger));
        }
    }
    best.map(|(id, _)| id)
}

/// Курс юнита в конце этого тика: на шаг ближе к угрозе, а без неё
/// к заданному курсу.
fn next_heading(world: &World, unit: &Unit, threat: Option<UnitId>) -> Vec2Fixed {
    let stats = world.game_data.unit_stats(unit.kind);
    let desired = match threat {
        Some(id) => match world.units.get(id) {
            // `None` здесь, если враг в той же точке: направления к нему нет.
            Some(enemy) => (enemy.position - unit.position).normalize(),
            // Угроза погибла, а новую юнит выберет, когда будет думать.
            // Начни он возвращаться к курсу уже сейчас, корпус дёргался бы
            // между двумя врагами.
            None => None,
        },
        None => wanted_facing(unit, stats),
    };
    match desired {
        Some(direction) => turn_towards(unit.heading, direction, stats.turning),
        None => unit.heading,
    }
}
