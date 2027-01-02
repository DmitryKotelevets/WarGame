//! Переход в укрытие: отряд, доехавший по приказу, сам встаёт за стенку
//! или в кусты рядом с точкой приказа.
//!
//! Ищут укрытие только те, кто доехал в этом тике. Отряд, который сам
//! бегает посреди боя, спорил бы с игроком. Поэтому же не ищет тот, кто
//! держит позицию, и тот, кто доехал уже в укрытие: точку выбрал игрок.
//!
//! Откуда ждать огня, говорит заданный курс (`facing.rs`), а без него
//! ближайший враг. Не известно ни то, ни другое: отряд остаётся на месте,
//! потому что прикрывает стенка только со своей стороны.
//!
//! Годится место, из которого можно стрелять в сторону угрозы. За серединой
//! высокой стены отряд укрыт, но бесполезен. У её угла враг виден
//! наискосок, там отряд встанет. Идёт он только по прямой, как в погоне
//! (`pursuit.rs`): обход стенки увёл бы его далеко от точки приказа.
//!
//! В пути состояние `UnitState::TakingCover`: на врага отряд не отвлекается.
//! Иначе он вставал бы в поле как раз тогда, когда укрытие нужно. Дорога
//! не длиннее 6 м. Если место за это время заняли, отряд встаёт там, где
//! оказался, и другого не ищет. То же, если его три секунды не пускают
//! (`blocked_stop.rs`).
//!
//! Для детерминизма: доехавшие в одном тике выбирают по порядку номеров,
//! и каждый видит выбор предыдущих. От номеров результат зависит, как
//! и обмен местами (`place_swap.rs`): одно место на двоих иначе не поделить.

use crate::blocked_stop::Progress;
use crate::cover::{Cover, cover_at};
use crate::enemy_hold::is_standing;
use crate::fixed::Fixed;
use crate::line_of_fire::is_line_of_fire_clear;
use crate::map::{CELL_SIZE, CellCoord, Map};
use crate::movement::skip_clearance;
use crate::spatial_grid::SpatialGrid;
use crate::stance::Stance;
use crate::unit::{AttackReason, Unit, UnitId, UnitState};
use crate::vec2::Vec2Fixed;
use crate::wide_way::is_wide_way_clear;
use crate::world::World;

/// Не дальше скольких метров от точки приезда ищется укрытие.
const SEARCH_DISTANCE: i32 = 6;

/// На сколько метров в сторону угрозы должна быть открыта линия огня.
/// Проверяется то, что стоит у самого укрытия, а не вся дорога до врага:
/// он ещё сдвинется.
const OPEN_FIRE_DISTANCE: i32 = 6;

/// Ближе какого расстояния к центру клетки не должно быть чужого места.
/// Чуть меньше двух радиусов, как у поста в `post_return.rs`: соседние
/// клетки у стенки занимают двое, и округление этому не мешает.
fn free_distance() -> Fixed {
    Fixed::from_ratio(19, 10)
}

/// Откуда отряд ждёт огня.
#[derive(Clone, Copy)]
enum Threat {
    /// С этой стороны: вектор длины 1.
    Direction(Vec2Fixed),
    /// Из этой точки: здесь стоит ближайший враг.
    Enemy(Vec2Fixed),
}

/// Система: отправляет доехавшие отряды в укрытие и останавливает тех, чьё
/// место заняли по дороге. В `World::step()` идёт сразу после движения.
///
/// `arrived` это ответ `move_units` в этом же тике. `grid` построена из
/// нынешних позиций; сама система позиций не меняет.
pub fn take_cover(world: &mut World, grid: &SpatialGrid, arrived: &[UnitId]) {
    stop_at_taken_places(world, grid);

    for &id in arrived {
        let unit = match world.units.get(id) {
            Some(unit) => unit,
            None => panic!("take_cover: {id:?} was in the world a moment ago"),
        };
        let post = match choose_cover(world, unit) {
            Some(post) => post,
            None => continue,
        };
        // Второй поиск того же юнита, теперь для записи: пока выбиралось
        // место, мир был открыт только для чтения.
        if let Some(unit) = world.units.get_mut(id) {
            unit.path = vec![post];
            unit.state = UnitState::TakingCover { post };
            unit.progress = Progress::starting_at(unit.position);
            // Место теперь личное. Сосед по группе, который ещё едет,
            // обменялся бы с отрядом местами и вывел его в поле.
            unit.group_order = None;
        }
    }
}

/// Останавливает отряды, чьё будущее место уже занял кто-то стоящий.
/// Проезжающие не мешают: они сейчас уедут.
fn stop_at_taken_places(world: &mut World, grid: &SpatialGrid) {
    let mut stopped: Vec<UnitId> = Vec::new();
    for unit in world.units.iter() {
        let post = match unit.state {
            UnitState::TakingCover { post } => post,
            UnitState::Standing { .. }
            | UnitState::Moving
            | UnitState::Returning { .. }
            | UnitState::AttackMoving
            | UnitState::Attacking { .. } => continue,
        };
        for id in grid.units_in_radius(post, free_distance()) {
            let other = match world.units.get(id) {
                Some(other) => other,
                None => panic!("take_cover: {id:?} is not in the world: the grid is stale"),
            };
            if id != unit.id && is_standing(other) && is_near(other.position, post) {
                stopped.push(unit.id);
                break;
            }
        }
    }
    for id in stopped {
        if let Some(unit) = world.units.get_mut(id) {
            unit.stand_here();
        }
        // Отряд мог ждать обход: его столкнули за угол.
        world.path_queue.forget_unit(id);
    }
}

/// Место в укрытии для доехавшего юнита: центр клетки. `None`: остаться.
fn choose_cover(world: &World, unit: &Unit) -> Option<Vec2Fixed> {
    world.game_data.unit_stats(unit.kind).squad?;
    match unit.stance {
        Stance::HoldPosition => return None,
        Stance::Defensive | Stance::HoldFire | Stance::Aggressive => {}
    }
    let map = &world.map;
    // За краем карты укрытий нет.
    let here = map.cell_at(unit.position)?;
    let threat = threat_to(world, unit)?;
    if cover_from(map, here, unit.position, threat) != Cover::None {
        return None;
    }

    let claimed = claimed_places(world, unit);
    let farthest = Fixed::from_int(SEARCH_DISTANCE);
    // Лучшее из найденного: укрытие, расстояние до него и место.
    let mut best: Option<(Cover, Fixed, Vec2Fixed)> = None;
    for cell in cells_around(map, here) {
        let place = map.cell_center(cell);
        let distance = (place - unit.position).length();
        if !map.is_passable(cell) || distance > farthest {
            continue;
        }
        let cover = cover_from(map, cell, place, threat);
        if cover == Cover::None {
            continue;
        }
        // При полном равенстве остаётся найденное раньше: меньший номер
        // клетки.
        let is_better = match best {
            Some((best_cover, best_distance, _)) => {
                cover > best_cover || (cover == best_cover && distance < best_distance)
            }
            None => true,
        };
        // Дорогие проверки последними: до них доходят немногие клетки.
        if is_better
            && !claimed.iter().any(|claim| is_near(*claim, place))
            && is_wide_way_clear(map, unit.position, place, skip_clearance())
            && can_fire_towards(map, place, threat)
        {
            best = Some((cover, distance, place));
        }
    }
    best.map(|(_, _, place)| place)
}

/// Откуда юнит ждёт огня: заданный курс, без него ближайший враг, при
/// равных расстояниях меньший номер. `None`: ни курса, ни врагов.
fn threat_to(world: &World, unit: &Unit) -> Option<Threat> {
    if let Some(facing) = unit.facing {
        return Some(Threat::Direction(facing));
    }
    let mut nearest: Option<(Fixed, Vec2Fixed)> = None;
    for other in world.units.iter() {
        if other.side == unit.side {
            continue;
        }
        // Квадрат: порядок тот же, а корень на каждого врага не нужен.
        let distance = (other.position - unit.position).length_squared();
        let is_nearer = match nearest {
            Some((nearest_distance, _)) => distance < nearest_distance,
            None => true,
        };
        if is_nearer {
            nearest = Some((distance, other.position));
        }
    }
    nearest.map(|(_, position)| Threat::Enemy(position))
}

/// Направление из точки `place` на угрозу, длины 1. `None`: враг ровно
/// в этой точке.
fn towards(place: Vec2Fixed, threat: Threat) -> Option<Vec2Fixed> {
    match threat {
        Threat::Direction(direction) => Some(direction),
        Threat::Enemy(enemy) => (enemy - place).normalize(),
    }
}

/// Укрытие клетки `cell` для стоящего в точке `place` этой клетки.
fn cover_from(map: &Map, cell: CellCoord, place: Vec2Fixed, threat: Threat) -> Cover {
    match towards(place, threat) {
        // Пуля летит от угрозы, навстречу взгляду.
        Some(direction) => cover_at(map, cell, Vec2Fixed::ZERO - direction),
        None => Cover::None,
    }
}

/// Открыта ли из точки `place` линия огня в сторону угрозы: на
/// `OPEN_FIRE_DISTANCE` или до врага, если он ближе. За краем карты
/// стрелять не в кого, туда линия закрыта.
fn can_fire_towards(map: &Map, place: Vec2Fixed, threat: Threat) -> bool {
    let reach = Fixed::from_int(OPEN_FIRE_DISTANCE);
    if let Threat::Enemy(enemy) = threat
        && (enemy - place).length() <= reach
    {
        return is_line_of_fire_clear(map, place, enemy);
    }
    match towards(place, threat) {
        Some(direction) => is_line_of_fire_clear(map, place, place + direction.scale(reach)),
        None => false,
    }
}

/// Клетки карты в квадрате вокруг `centre`, куда попадает весь круг поиска.
/// По порядку номеров: сначала меньший y, в строке меньший x.
fn cells_around(map: &Map, centre: CellCoord) -> Vec<CellCoord> {
    // Клетка сверху: дробная часть деления отброшена, а лишние клетки
    // отсеет проверка расстояния.
    let reach = (SEARCH_DISTANCE / CELL_SIZE + 1).unsigned_abs();
    let mut cells = Vec::new();
    for y in centre.y.saturating_sub(reach)..=centre.y + reach {
        for x in centre.x.saturating_sub(reach)..=centre.x + reach {
            let cell = CellCoord { x, y };
            if map.contains(cell) {
                cells.push(cell);
            }
        }
    }
    cells
}

/// Места, которые для `unit` заняты. Враг занимает то, где он сейчас:
/// куда он едет, отряд знать не может. Свой занимает то, где встанет,
/// а стоящий и то, где его застали: с поста его могли столкнуть.
fn claimed_places(world: &World, unit: &Unit) -> Vec<Vec2Fixed> {
    let mut places = Vec::new();
    for other in world.units.iter() {
        if other.id == unit.id {
            continue;
        }
        if other.side != unit.side || is_standing(other) {
            places.push(other.position);
        }
        if other.side == unit.side {
            places.extend(other.destination());
            places.extend(post_of(other));
        }
    }
    // Каждая клетка сверяется со всем списком, поэтому в нём остаются только
    // места, которые могут ей помешать: те, что рядом с кругом поиска.
    let reach = Fixed::from_int(SEARCH_DISTANCE) + free_distance();
    places.retain(|place| (*place - unit.position).length_squared() <= reach * reach);
    places
}

/// Пост юнита. `None`: он едет или воюет по приказу.
fn post_of(unit: &Unit) -> Option<Vec2Fixed> {
    match unit.state {
        UnitState::Standing { post }
        | UnitState::Returning { post }
        | UnitState::TakingCover { post } => Some(post),
        UnitState::Attacking { reason, .. } => match reason {
            AttackReason::OnGuard { post } => Some(post),
            AttackReason::Ordered | AttackReason::OnTheMove { .. } => None,
        },
        UnitState::Moving | UnitState::AttackMoving => None,
    }
}

/// Не поместятся ли двое: один в точке `first`, другой в `second`.
fn is_near(first: Vec2Fixed, second: Vec2Fixed) -> bool {
    (first - second).length() < free_distance()
}
