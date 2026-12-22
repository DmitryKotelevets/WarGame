//! Корпус и стены: насколько корпус зашёл в стену и куда его из неё
//! вытолкнуть.
//!
//! Корпус это круг вокруг центра юнита. Правило: от центра до любой
//! клетки стены не меньше радиуса (касание разрешено). Радиус пока один
//! на всех, `UNIT_RADIUS`.
//!
//! Как выталкивается корпус. Ищется ближайшая к центру точка стены,
//! и центр отъезжает от неё по прямой на столько, сколько не хватает
//! до радиуса. От ровной стены это сдвиг поперёк неё, от угла по линии
//! «угол, центр». Во внутреннем углу стен две, поэтому сдвиг
//! повторяется, каждый раз от ближней стены: дальняя нередко
//! освобождается сама.
//!
//! Почему места всегда хватает. Радиус не больше половины клетки,
//! значит, в центре любой проходимой клетки корпус помещается,
//! даже в проходе шириной в клетку: там он касается обеих стен.
//!
//! Функции чистые. Кто ими пользуется: точка приказа и места строя
//! отодвигаются от стен (`command.rs`, `formation.rs`), столкновения
//! выталкивают корпус каждый тик (`collision.rs`), движение не отворачивает
//! от соседа в стену (`movement.rs`).

use crate::fixed::Fixed;
use crate::map::{CELL_SIZE, CellCoord, Map};
use crate::vec2::Vec2Fixed;

/// Сколько раз подряд корпус сдвигается от ближней стены. Во внутреннем
/// углу хватает двух сдвигов; запас нужен на то, что после сдвига
/// от одной стены ближней может снова стать прежняя.
const MAX_PUSHES: u32 = 4;

/// Стена, которая к точке ближе радиуса.
struct NearWall {
    cell: CellCoord,
    /// Вектор от ближайшей точки стены к нашей точке.
    away: Vec2Fixed,
    /// Его длина.
    distance: Fixed,
}

/// Сдвигает точку `point` от стен так, чтобы до каждой было не меньше
/// `radius`. Если стен ближе радиуса нет, точка не меняется.
///
/// Точка в стене не меняется: из стены юнит выезжает сам (решение № 39).
/// За краем карты стен нет, но край стены, стоящей у границы, выталкивает
/// и оттуда: юнит, огибающий её снаружи, не должен заезжать в неё
/// корпусом.
///
/// Радиус больше половины клетки это паника: такой корпус мог бы
/// не поместиться и в центре проходимой клетки.
pub fn push_out_of_walls(map: &Map, point: Vec2Fixed, radius: Fixed) -> Vec2Fixed {
    check_radius(radius);
    let mut result = point;
    for _ in 0..MAX_PUSHES {
        if is_in_wall(map, result) {
            return result;
        }
        let wall = match nearest_wall(map, result, radius) {
            Some(wall) => wall,
            None => return result,
        };
        let direction = match wall.away.normalize() {
            Some(direction) => direction,
            // Точка ровно на границе стены: вектора от неё нет. Тогда
            // прочь это от центра клетки стены к центру своей клетки.
            None => {
                let between_centres = own_cell_center(result) - map.cell_center(wall.cell);
                match between_centres.normalize() {
                    Some(direction) => direction,
                    None => panic!("push_out_of_walls: the wall is the cell of the point itself"),
                }
            }
        };
        result = result + direction.scale(radius - wall.distance);
    }
    result
}

/// Насколько корпус радиуса `radius` с центром в `point` зашёл в стену:
/// ноль, если не зашёл или только касается. Центр в стене считается
/// заходом на весь радиус.
///
/// Радиус больше половины клетки это паника, как выше.
pub fn wall_overlap(map: &Map, point: Vec2Fixed, radius: Fixed) -> Fixed {
    check_radius(radius);
    if is_in_wall(map, point) {
        return radius;
    }
    match nearest_wall(map, point, radius) {
        Some(wall) => radius - wall.distance,
        None => Fixed::ZERO,
    }
}

/// Помещается ли корпус в точке: заход в стену не больше 1/64 единицы.
/// Допуск нужен на округление: выталкивание из угла оставляет заход
/// в несколько долей `Fixed`.
pub fn body_fits(map: &Map, point: Vec2Fixed, radius: Fixed) -> bool {
    wall_overlap(map, point, radius) <= Fixed::from_ratio(1, 64)
}

/// Ближайшая к точке клетка стены из тех, что ближе радиуса. Из двух
/// равноудалённых берётся первая по порядку обхода: нижняя, в ряду левая.
///
/// Радиус не больше половины клетки, поэтому достаточно посмотреть
/// клетку точки и восемь вокруг неё.
fn nearest_wall(map: &Map, point: Vec2Fixed, radius: Fixed) -> Option<NearWall> {
    // Номера со знаком: точка бывает и за краем карты.
    let own_x = signed_cell_number(point.x);
    let own_y = signed_cell_number(point.y);
    let half_cell = half_cell();

    let mut nearest: Option<NearWall> = None;
    for y in own_y - 1..=own_y + 1 {
        for x in own_x - 1..=own_x + 1 {
            // Отрицательный номер в `u32` не превращается: такой клетки нет.
            let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
                continue;
            };
            let cell = CellCoord { x, y };
            if !map.contains(cell) {
                continue;
            }
            if map.is_passable(cell) {
                continue;
            }
            // Ближайшая точка квадрата: каждая координата зажимается
            // между его сторонами.
            let centre = map.cell_center(cell);
            let closest = Vec2Fixed::new(
                point.x.clamp(centre.x - half_cell, centre.x + half_cell),
                point.y.clamp(centre.y - half_cell, centre.y + half_cell),
            );
            let away = point - closest;
            let distance = away.length();
            if distance >= radius {
                continue;
            }
            let is_nearer = match &nearest {
                Some(found) => distance < found.distance,
                None => true,
            };
            if is_nearer {
                nearest = Some(NearWall {
                    cell,
                    away,
                    distance,
                });
            }
        }
    }
    nearest
}

/// Половина клетки: наибольший радиус, с которым корпус помещается
/// в центре любой проходимой клетки.
pub(crate) fn half_cell() -> Fixed {
    Fixed::from_int(CELL_SIZE) / Fixed::from_int(2)
}

/// Лежит ли точка в непроходимой клетке. Вне карты стен нет.
fn is_in_wall(map: &Map, point: Vec2Fixed) -> bool {
    match map.cell_at(point) {
        Some(cell) => !map.is_passable(cell),
        None => false,
    }
}

/// Номер клетки по координате. У точки левее или ниже карты он
/// отрицательный.
fn signed_cell_number(coordinate: Fixed) -> i64 {
    coordinate.floor_to_int().div_euclid(i64::from(CELL_SIZE))
}

/// Центр клетки, в которой лежит точка. От `Map::cell_center` отличается
/// тем, что годится и для точки за краем карты.
fn own_cell_center(point: Vec2Fixed) -> Vec2Fixed {
    let half_cell = half_cell();
    let center = |coordinate: Fixed| match i32::try_from(signed_cell_number(coordinate)) {
        Ok(number) => Fixed::from_int(number * CELL_SIZE) + half_cell,
        Err(_) => panic!("wall_push: cell number does not fit in i32"),
    };
    Vec2Fixed::new(center(point.x), center(point.y))
}

/// Паника, если радиус не положительный или больше половины клетки.
fn check_radius(radius: Fixed) {
    let half_cell = half_cell();
    if radius <= Fixed::ZERO || radius > half_cell {
        panic!(
            "wall_push: radius must be positive and not larger than half a cell, \
             got {radius:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::Map;
    use crate::test_maps::{map_from, random_map};
    use proptest::prelude::*;

    /// Точка с координатами в четвертях единицы: `quarters(5, 2)` это
    /// (1,25; 0,5). Клетка это 8 четвертей.
    fn quarters(x: i32, y: i32) -> Vec2Fixed {
        Vec2Fixed::new(Fixed::from_ratio(x, 4), Fixed::from_ratio(y, 4))
    }

    /// Одна клетка стены посреди карты 5 на 5: x и y от 4 до 6.
    fn map_with_a_block() -> Map {
        map_from(&[".....", ".....", "..#..", ".....", "....."])
    }

    /// Допуск на округление: 1/1000.
    fn rounding() -> Fixed {
        Fixed::from_ratio(1, 1000)
    }

    #[test]
    fn point_far_from_walls_is_not_moved() {
        let map = map_with_a_block();
        assert_eq!(
            push_out_of_walls(&map, quarters(4, 5), Fixed::ONE),
            quarters(4, 5)
        );
        assert_eq!(wall_overlap(&map, quarters(4, 5), Fixed::ONE), Fixed::ZERO);
    }

    #[test]
    fn touching_a_wall_is_not_an_overlap() {
        // До левой стороны стены ровно 1.
        let map = map_with_a_block();
        assert_eq!(
            push_out_of_walls(&map, quarters(12, 20), Fixed::ONE),
            quarters(12, 20)
        );
        assert_eq!(
            wall_overlap(&map, quarters(12, 20), Fixed::ONE),
            Fixed::ZERO
        );
    }

    #[test]
    fn body_is_pushed_straight_away_from_a_flat_side() {
        let map = map_with_a_block();
        // Слева от стены, до неё 1/2; снизу, до неё 1/4.
        assert_eq!(
            push_out_of_walls(&map, quarters(14, 20), Fixed::ONE),
            quarters(12, 20)
        );
        assert_eq!(
            push_out_of_walls(&map, quarters(18, 15), Fixed::ONE),
            quarters(18, 12)
        );
        assert_eq!(
            wall_overlap(&map, quarters(18, 15), Fixed::ONE),
            Fixed::from_ratio(3, 4)
        );
    }

    #[test]
    fn body_is_pushed_away_from_a_corner_along_the_line_to_it() {
        // Угол стены (4, 4), точка (3,5; 3,5): до угла 0,707, по обеим
        // осям одинаково.
        let map = map_with_a_block();
        let pushed = push_out_of_walls(&map, quarters(14, 14), Fixed::ONE);
        assert_eq!(pushed.x, pushed.y);
        let distance = (pushed - quarters(16, 16)).length();
        assert!((distance - Fixed::ONE).abs() < rounding(), "{distance:?}");
    }

    #[test]
    fn body_in_an_inner_corner_is_pushed_from_both_walls() {
        // Стены слева (x до 2) и снизу (y до 2).
        let map = map_from(&["#...", "#...", "#...", "####"]);
        assert_eq!(
            push_out_of_walls(&map, quarters(9, 10), Fixed::ONE),
            quarters(12, 12)
        );
    }

    #[test]
    fn body_in_a_passage_one_cell_wide_is_put_in_the_middle() {
        // Проход это x от 2 до 4: ровно диаметр корпуса.
        let map = map_from(&["#.#", "#.#", "#.#"]);
        for x in [8, 9, 11, 12, 14, 15] {
            assert_eq!(
                push_out_of_walls(&map, quarters(x, 12), Fixed::ONE),
                quarters(12, 12),
                "x = {x}/4"
            );
        }
    }

    #[test]
    fn point_exactly_on_the_border_of_a_wall_goes_straight_out() {
        // Правая сторона стены это x = 6; точка на ней принадлежит
        // проходимой клетке справа. Направления от стены нет: точка
        // касается её.
        let map = map_with_a_block();
        assert_eq!(
            push_out_of_walls(&map, quarters(24, 19), Fixed::ONE),
            quarters(28, 19)
        );
        assert_eq!(wall_overlap(&map, quarters(24, 19), Fixed::ONE), Fixed::ONE);
    }

    #[test]
    fn point_inside_a_wall_is_not_moved_and_overlaps_completely() {
        let map = map_with_a_block();
        assert_eq!(
            push_out_of_walls(&map, quarters(18, 18), Fixed::ONE),
            quarters(18, 18)
        );
        assert_eq!(wall_overlap(&map, quarters(18, 18), Fixed::ONE), Fixed::ONE);
    }

    #[test]
    fn wall_at_the_edge_pushes_from_outside_the_map_too() {
        let map = map_from(&["##", "##"]);
        // В 1/4 левее карты и ровно на её правом краю.
        assert_eq!(
            push_out_of_walls(&map, quarters(-1, 5), Fixed::ONE),
            quarters(-4, 5)
        );
        assert_eq!(
            push_out_of_walls(&map, quarters(16, 5), Fixed::ONE),
            quarters(20, 5)
        );
        assert_eq!(
            wall_overlap(&map, quarters(-1, 5), Fixed::ONE),
            Fixed::from_ratio(3, 4)
        );
        // Далеко за краем стен нет.
        assert_eq!(
            push_out_of_walls(&map, quarters(-40, 5), Fixed::ONE),
            quarters(-40, 5)
        );
    }

    #[test]
    fn smaller_radius_may_come_closer() {
        let map = map_with_a_block();
        let half = Fixed::from_ratio(1, 2);
        assert_eq!(
            push_out_of_walls(&map, quarters(14, 20), half),
            quarters(14, 20)
        );
        assert_eq!(
            push_out_of_walls(&map, quarters(15, 20), half),
            quarters(14, 20)
        );
    }

    #[test]
    #[should_panic(expected = "radius must be positive and not larger than half a cell")]
    fn radius_larger_than_half_a_cell_is_a_panic() {
        push_out_of_walls(&map_with_a_block(), quarters(4, 4), Fixed::from_ratio(5, 4));
    }

    proptest! {
        /// На любой карте корпус после выталкивания свободен, центр
        /// не в стене, а второй вызов почти ничего не меняет.
        #[test]
        fn pushed_body_is_free(
            size_x in 1u32..=12,
            size_y in 1u32..=12,
            walls in prop::collection::vec(0u8..10, 144),
            // Точка в шестнадцатых; остаток от деления кладёт её в карту.
            x in 0i32..10_000,
            y in 0i32..10_000,
        ) {
            let map = random_map(size_x, size_y, &walls);
            let point = Vec2Fixed::new(
                Fixed::from_ratio(x % (32 * size_x as i32), 16),
                Fixed::from_ratio(y % (32 * size_y as i32), 16),
            );
            let cell = map.cell_at(point).expect("точка на карте");
            let pushed = push_out_of_walls(&map, point, Fixed::ONE);
            if !map.is_passable(cell) {
                prop_assert_eq!(pushed, point);
                return Ok(());
            }
            let pushed_cell = map.cell_at(pushed);
            prop_assert!(pushed_cell.is_some_and(|cell| map.is_passable(cell)));
            prop_assert!(wall_overlap(&map, pushed, Fixed::ONE) <= Fixed::from_ratio(1, 64));

            let again = push_out_of_walls(&map, pushed, Fixed::ONE);
            prop_assert!((again - pushed).length() <= Fixed::from_ratio(1, 64));
        }
    }
}
