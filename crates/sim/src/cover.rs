//! Укрытие: защищён ли отряд от выстрела с данной стороны и насколько.
//!
//! Тяжёлое укрытие даёт всё, через что нельзя пройти: высокая стена, низкая
//! стенка, остов. Оно должно стоять в соседней клетке, и только в одной
//! из четырёх по сторонам. Клетки наискосок не считаются: у длинной стенки
//! они закрыли бы отряду и бока, и заход с фланга ничего бы не давал.
//! Каждая сторона прикрывает от огня под углом до 60° от направления на неё.
//!
//! Лёгкое укрытие это кусты в самой клетке. Они прикрывают отовсюду.
//!
//! Важен только угол, а не то, пересекла ли пуля стенку. Поэтому отряд
//! у края стенки укрыт и от выстрела чуть мимо неё. Без этого не было бы
//! укрытия за углом высокой стены: сквозь неё никто не стреляет.
//!
//! Ответ считается заново по карте и нигде не хранится: остов появляется
//! и исчезает, и помнить укрытие значило бы следить за этим.
//!
//! На попадания и урон укрытие пока не влияет: это шаг 9.5.

use crate::enemy_hold::is_standing;
use crate::fixed::Fixed;
use crate::map::{CellCoord, CellObject, Map};
use crate::unit::Unit;
use crate::vec2::Vec2Fixed;
use crate::world::World;

/// Насколько отряд укрыт. Варианты идут по возрастанию защиты: `max`
/// от двух укрытий даёт лучшее.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Cover {
    None,
    Light,
    Heavy,
}

/// Укрытие клетки `cell` от летящего вдоль `flight` (вектор длины 1).
///
/// Спрашивает про клетку, а не про юнит: так можно сравнить места, где ещё
/// никто не стоит. Клетка вне карты это паника, как у методов `Map`.
pub fn cover_at(map: &Map, cell: CellCoord, flight: Vec2Fixed) -> Cover {
    let in_cell = match map.object(cell) {
        CellObject::Bushes => Cover::Light,
        CellObject::None | CellObject::LowWall => Cover::None,
    };
    if is_behind_an_obstacle(map, cell, flight) {
        in_cell.max(Cover::Heavy)
    } else {
        in_cell
    }
}

/// Стоит ли в соседней клетке препятствие с той стороны, откуда летит.
fn is_behind_an_obstacle(map: &Map, cell: CellCoord, flight: Vec2Fixed) -> bool {
    // Косинус 60° это ровно половина. Соседи лежат по осям, поэтому косинус
    // угла между полётом и направлением от соседа к клетке это сама
    // координата полёта, со знаком.
    let border = Fixed::from_ratio(1, 2);
    let minus_border = Fixed::ZERO - border;

    // Летит в сторону −x: препятствие нужно с +x, и так далее. Выстрел
    // наискосок подходит сразу двум сторонам, хватит любой из них.
    (flight.x <= minus_border && is_obstacle(map, Some(cell.x + 1), Some(cell.y)))
        || (flight.x >= border && is_obstacle(map, cell.x.checked_sub(1), Some(cell.y)))
        || (flight.y <= minus_border && is_obstacle(map, Some(cell.x), Some(cell.y + 1)))
        || (flight.y >= border && is_obstacle(map, Some(cell.x), cell.y.checked_sub(1)))
}

/// Непроходима ли клетка. `None` вместо номера значит «левее или ниже
/// карты»; за краем карты препятствий нет.
fn is_obstacle(map: &Map, x: Option<u32>, y: Option<u32>) -> bool {
    match (x, y) {
        (Some(x), Some(y)) => {
            let cell = CellCoord { x, y };
            map.contains(cell) && !map.is_passable(cell)
        }
        (None, _) | (_, None) => false,
    }
}

/// Укрытие юнита от летящего вдоль `flight` (вектор длины 1).
///
/// Укрывается только отряд и только стоя: едущий не прижимается к стенке,
/// а машина за ней не помещается.
pub fn unit_cover(world: &World, unit: &Unit, flight: Vec2Fixed) -> Cover {
    if world.game_data.unit_stats(unit.kind).squad.is_none() || !is_standing(unit) {
        return Cover::None;
    }
    match world.map.cell_at(unit.position) {
        Some(cell) => cover_at(&world.map, cell, flight),
        // За краем карты нет ни стен, ни кустов.
        None => Cover::None,
    }
}
