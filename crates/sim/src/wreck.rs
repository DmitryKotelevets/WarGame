//! Остов: подбитая машина закрывает клетку, в которой погибла.
//!
//! Лежит он заданное время (`GameData::wreck_ticks`), потом клетка снова
//! проходима: иначе узкие проходы со временем забились бы навсегда. Срок
//! записан в самом остове, поэтому правка параметров посреди игры
//! действует только на новые.
//!
//! Остов это обычная непроходимая клетка карты. Поиск пути, зазоры,
//! выталкивание корпуса и места строя уже умеют стены, и своих правил
//! остову не нужно. Список `World::wrecks` только помнит, какие из
//! непроходимых клеток остовы и как они повёрнуты.
//!
//! Главная работа здесь другая. Остов это первое, что меняет карту
//! во время игры, а планы юнитов построены по прежней: точка пути, пост
//! или место в строю могли оказаться в закрытой клетке. Доехать туда
//! нельзя, и юнит бросил бы приказ. Поэтому вместе с остовом один раз
//! исправляются все такие точки (`clear_cell`). Путь, который остов
//! пересёк между точками, исправлять не нужно: юнит сам запросит обход,
//! когда перестанет видеть следующую точку (`lost_point.rs`).
//!
//! Живой, чей центр оказался в клетке остова, рывком не сдвигается: едущий
//! выезжает сам (решение № 39), стоящего уводит оттуда сдвинутый пост
//! (`post_return.rs`).

use crate::fixed::Fixed;
use crate::hash::StateHasher;
use crate::map::{CELL_SIZE, CellCoord, Map};
use crate::tick::Tick;
use crate::unit::{AttackReason, UNIT_RADIUS, UnitKind, UnitState};
use crate::vec2::Vec2Fixed;
use crate::wall_push::push_out_of_walls;
use crate::world::World;

/// Остов.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Wreck {
    /// Клетка, которую он закрывает: та, где был центр машины.
    pub cell: CellCoord,
    /// Курс, с которым машина погибла.
    pub heading: Vec2Fixed,
    /// Тик, в конце которого остов исчезнет.
    pub disappears_at: Tick,
}

/// Записывает остовы в хеш мира: сначала их число, потом каждый.
pub fn hash_wrecks(wrecks: &[Wreck], hasher: &mut StateHasher) {
    let count = match u64::try_from(wrecks.len()) {
        Ok(count) => count,
        Err(_) => panic!("Wreck: wreck count does not fit in u64"),
    };
    hasher.write_u64(count);
    for wreck in wrecks {
        // Разбор на поля целиком: новое поле без строки в хеше
        // не скомпилируется.
        let Wreck {
            cell,
            heading,
            disappears_at,
        } = wreck;
        hasher.write_u32(cell.x);
        hasher.write_u32(cell.y);
        hasher.write_i64(heading.x.raw());
        hasher.write_i64(heading.y.raw());
        hasher.write_u32(disappears_at.raw());
    }
}

/// Система: убирает остовы, у которых вышел срок, и открывает их клетки.
/// В `World::step()` идёт перед `leave_wrecks`.
///
/// Чужие планы исправлять не нужно: старые пути остались проезжими.
/// Начатый поиск пути тоже продолжается: найденный им путь верен,
/// хотя через открытую клетку мог бы быть короче.
pub fn remove_old_wrecks(world: &mut World) {
    let tick = world.tick;
    let map = &mut world.map;
    // `retain` оставляет в списке те остовы, для которых ответ `true`.
    world.wrecks.retain(|wreck| {
        if tick < wreck.disappears_at {
            return true;
        }
        map.set_passable(wreck.cell, true);
        false
    });
}

/// Система: ставит остовы на место техники, погибшей в этом тике.
/// В `World::step()` идёт прямо перед удалением погибших.
///
/// Погибший узнаётся по нулю здоровья, а не по отметке на удаление:
/// убрать юнита из мира можно и без гибели.
pub fn leave_wrecks(world: &mut World) {
    // Сначала список, потом изменения: они касаются и самих юнитов.
    let disappears_at = world.tick.after(world.game_data.wreck_ticks);
    let mut new_wrecks: Vec<Wreck> = Vec::new();
    for unit in world.units.iter() {
        if unit.health > 0 {
            continue;
        }
        match unit.kind {
            UnitKind::Infantry => continue,
            UnitKind::Vehicle | UnitKind::Artillery => {}
        }
        // Вне карты клеток нет, закрывать нечего.
        if let Some(cell) = world.map.cell_at(unit.position) {
            new_wrecks.push(Wreck {
                cell,
                heading: unit.heading,
                disappears_at,
            });
        }
    }

    for wreck in new_wrecks {
        // Здесь уже лежит остов: второй ничего не добавит.
        if !world.map.is_passable(wreck.cell) {
            continue;
        }
        world.map.set_passable(wreck.cell, false);
        world.wrecks.push(wreck);
        clear_cell(world, wreck.cell);
    }
}

/// Убирает из клетки `cell`, только что закрытой, всё, куда юниты
/// собирались: точки пути, посты, места в строю, цели атаки в движении.
fn clear_cell(world: &mut World, cell: CellCoord) {
    // `world.map` и `world.units` это разные поля, поэтому карту можно
    // читать, пока юниты меняются.
    let map = &world.map;
    for unit in world.units.iter_mut() {
        clear_path(map, cell, &mut unit.path);
        match &mut unit.state {
            UnitState::Standing { post }
            | UnitState::Returning { post }
            | UnitState::TakingCover { post } => {
                move_aside(map, cell, post);
            }
            UnitState::Moving | UnitState::AttackMoving => {}
            UnitState::Attacking { target: _, reason } => match reason {
                AttackReason::Ordered => {}
                AttackReason::OnTheMove { goal } => move_aside(map, cell, goal),
                AttackReason::OnGuard { post } => move_aside(map, cell, post),
            },
        }
    }
    world.path_queue.clear_cell(map, cell);
}

/// Исправляет путь: промежуточные точки в клетке `cell` выбрасываются,
/// последняя сдвигается. Последняя это место юнита, без неё пути нет.
pub fn clear_path(map: &Map, cell: CellCoord, path: &mut Vec<Vec2Fixed>) {
    let mut last = match path.pop() {
        Some(last) => last,
        // Пути нет: исправлять нечего.
        None => return,
    };
    path.retain(|point| map.cell_at(*point) != Some(cell));
    move_aside(map, cell, &mut last);
    path.push(last);
}

/// Сдвигает точку, в которой корпус задел бы клетку `cell`, на ближайшее
/// свободное место. Остальные точки не меняются.
pub fn move_aside(map: &Map, cell: CellCoord, point: &mut Vec2Fixed) {
    if touches_cell(map, cell, *point) {
        *point = nearest_free_point(map, *point);
    }
}

/// Ближе ли точка к клетке, чем радиус корпуса. Внутри клетки тоже да.
fn touches_cell(map: &Map, cell: CellCoord, point: Vec2Fixed) -> bool {
    let center = map.cell_center(cell);
    let half_cell = Fixed::from_ratio(CELL_SIZE, 2);
    // Ближайшая к `point` точка клетки.
    let nearest = Vec2Fixed::new(
        point.x.max(center.x - half_cell).min(center.x + half_cell),
        point.y.max(center.y - half_cell).min(center.y + half_cell),
    );
    (point - nearest).length() < UNIT_RADIUS
}

/// Свободное место рядом с точкой. Точка в проходимой клетке только
/// отодвигается от стен. Точка в стене заменяется центром проходимой
/// клетки: ближайшей в самом близком кольце клеток, где такая есть.
///
/// Точка вне карты не меняется, и точка на карте без проходимых клеток
/// тоже.
pub fn nearest_free_point(map: &Map, point: Vec2Fixed) -> Vec2Fixed {
    let cell = match map.cell_at(point) {
        Some(cell) => cell,
        None => return point,
    };
    if map.is_passable(cell) {
        return push_out_of_walls(map, point, UNIT_RADIUS);
    }
    let last_ring = map.size_x().max(map.size_y());
    for ring in 1..=last_ring {
        // `saturating_sub` не уходит ниже нуля: кольцо обрезается краем
        // карты.
        let first_x = cell.x.saturating_sub(ring);
        let first_y = cell.y.saturating_sub(ring);
        let last_x = (cell.x + ring).min(map.size_x() - 1);
        let last_y = (cell.y + ring).min(map.size_y() - 1);
        let mut best: Option<(Fixed, Vec2Fixed)> = None;
        for y in first_y..=last_y {
            for x in first_x..=last_x {
                // Клетки внутри кольца тоже попадают сюда, но они
                // непроходимы: иначе поиск кончился бы раньше.
                let candidate = CellCoord { x, y };
                if !map.is_passable(candidate) {
                    continue;
                }
                let center = map.cell_center(candidate);
                let distance = (center - point).length();
                let is_closer = match best {
                    // Строго меньше: из равных остаётся первая по порядку.
                    Some((best_distance, _)) => distance < best_distance,
                    None => true,
                };
                if is_closer {
                    best = Some((distance, center));
                }
            }
        }
        if let Some((_, center)) = best {
            return center;
        }
    }
    point
}
