//! Высота земли в точке: всё, что стоит на рельефе, спрашивает её здесь.
//!
//! Землю рисует `terrain`: одна сетка, вершины в углах клеток, на каждой
//! клетке два треугольника. Этот модуль считает высоту той же самой
//! поверхности в любой точке. По ней встают кубы юнитов, ложатся кольца
//! выделения и маркер приказа, на ней ищется точка под курсором.
//!
//! Высота считается по карте при каждом вызове, без запомненной копии:
//! копию пришлось бы обновлять, когда карта начнёт меняться (веха 10).
//!
//! За краем карты земли нет, и высота там 0. Так было до появления
//! карты, а правила «юнит внутри карты» в симуляции пока нет.
//!
//! Это только картинка: в симуляции юниты двумерны, высота туда
//! не возвращается.

use std::f32::consts::TAU;

use bevy::prelude::*;
use sim::map::{CELL_SIZE, Map};

use crate::cursor::ground_point;
use crate::terrain::corner_height;

/// На сколько линии на земле приподняты над ней (метры): линия точно
/// на поверхности мерцала бы, споря с ней за пиксели.
pub const GROUND_LIFT: f32 = 0.05;

/// Из скольких отрезков самое меньшее состоит кольцо на земле.
const MIN_RING_SEGMENTS: u32 = 32;

/// Наибольшая длина отрезка кольца, метры: сторона клетки. У большого
/// круга из 32 отрезков каждый был бы в несколько клеток и уходил бы
/// под холм.
const MAX_RING_SEGMENT_LENGTH: f32 = CELL_SIZE as f32;

/// На сколько шагов делится путь луча от верха рельефа до высоты 0.
const RAY_STEPS: u32 = 64;

/// Сколько раз отрезок луча делится пополам при уточнении точки.
/// Шаг не длиннее нескольких метров, после 16 делений остаток меньше
/// миллиметра.
const RAY_HALVINGS: u32 = 16;

/// Высота самого высокого места земли, в метрах. Считается один раз
/// при запуске. Нужна лучу курсора: выше этой высоты земли нет,
/// и искать её там незачем.
#[derive(Resource, Clone, Copy, PartialEq, Debug)]
pub struct GroundTop {
    pub height: f32,
}

/// Самое высокое место земли на карте, но не ниже 0. Поверхность
/// состоит из плоских треугольников, поэтому её верх это самая
/// высокая вершина.
pub fn ground_top(map: &Map) -> GroundTop {
    let mut height: f32 = 0.0;
    for corner_y in 0..=map.size_y() {
        for corner_x in 0..=map.size_x() {
            height = height.max(corner_height(map, corner_x, corner_y));
        }
    }
    GroundTop { height }
}

/// Высота земли под точкой Bevy (`x`, `z`), в метрах.
pub fn ground_height(map: &Map, x: f32, z: f32) -> f32 {
    // Положение в клетках: целая часть это номер клетки, дробная это
    // место внутри неё. Ось y симуляции это -z Bevy (решение № 31).
    let cell_size = CELL_SIZE as f32;
    let cells_x = x / cell_size;
    let cells_y = -z / cell_size;

    let size_x = map.size_x() as f32;
    let size_y = map.size_y() as f32;
    if cells_x < 0.0 || cells_y < 0.0 || cells_x > size_x || cells_y > size_y {
        // За краем карты.
        return 0.0;
    }

    // Точка ровно на правом или дальнем краю карты относится к последней
    // клетке: клетки с номером `size` нет.
    let cell_x = cells_x.floor().min(size_x - 1.0);
    let cell_y = cells_y.floor().min(size_y - 1.0);
    // Место внутри клетки: от 0 до 1 по каждой оси.
    let right = cells_x - cell_x;
    let far = cells_y - cell_y;

    // Номера клеток неотрицательны и меньше размера карты: проверено выше.
    let corner_x = cell_x as u32;
    let corner_y = cell_y as u32;
    let near_left = corner_height(map, corner_x, corner_y);
    let near_right = corner_height(map, corner_x + 1, corner_y);
    let far_left = corner_height(map, corner_x, corner_y + 1);
    let far_right = corner_height(map, corner_x + 1, corner_y + 1);

    // Клетка разрезана диагональю от ближнего правого угла к дальнему
    // левому, как в `terrain::terrain_indices`. Высота считается по тому
    // треугольнику, в который попала точка: от его прямого угла вдоль
    // двух сторон.
    if right + far <= 1.0 {
        // Ближний левый треугольник.
        near_left + right * (near_right - near_left) + far * (far_left - near_left)
    } else {
        // Дальний правый треугольник.
        far_right + (1.0 - right) * (far_left - far_right) + (1.0 - far) * (near_right - far_right)
    }
}

/// Точка на земле под точкой Bevy: те же x и z, высота земли.
pub fn on_ground(map: &Map, point: Vec3) -> Vec3 {
    Vec3::new(point.x, ground_height(map, point.x, point.z), point.z)
}

/// Где луч встречает землю. Луч, идущий вверх или вдоль земли,
/// её не встречает: `None`.
///
/// `top` это высота, выше которой земли нет (`GroundTop`). Луч проходится
/// шагами от этой высоты до высоты 0. Между последней точкой над землёй
/// и первой под ней место уточняется делением отрезка пополам.
///
/// Земля ниже высоты 0 не поддерживается: формат карты даёт только
/// высоты от 0.
pub fn ray_ground_point(map: &Map, top: GroundTop, ray: Ray3d) -> Option<Vec3> {
    // Конец пути: место, где луч пересекает плоскость высоты 0. Глубже
    // земли нет.
    let end = ground_point(ray)?;
    if top.height <= 0.0 {
        // Карта ровная: плоскость высоты 0 и есть земля.
        return Some(end);
    }

    // Расстояния вдоль луча. `ray.direction.y` отрицателен: иначе луч
    // не дошёл бы до плоскости, и `ground_point` вернул бы `None`.
    let end_distance = ray.origin.distance(end);
    let top_distance = (ray.origin.y - top.height) / -ray.direction.y;
    // Камера ниже верха рельефа: идём от самой камеры.
    let start_distance = top_distance.max(0.0);

    // Последнее расстояние, на котором луч ещё над землёй.
    let mut above = start_distance;
    for step in 0..=RAY_STEPS {
        let fraction = step as f32 / RAY_STEPS as f32;
        let distance = start_distance + (end_distance - start_distance) * fraction;
        if is_above_ground(map, ray.get_point(distance)) {
            above = distance;
            continue;
        }

        // Первая точка не над землёй. Земля где-то между `above` и ней.
        let mut below = distance;
        for _ in 0..RAY_HALVINGS {
            let middle = (above + below) / 2.0;
            if is_above_ground(map, ray.get_point(middle)) {
                above = middle;
            } else {
                below = middle;
            }
        }
        return Some(on_ground(map, ray.get_point(below)));
    }

    // Сюда луч приходит, только если вся земля на его пути ниже 0.
    Some(end)
}

/// Выше ли точка, чем земля под ней.
fn is_above_ground(map: &Map, point: Vec3) -> bool {
    point.y > ground_height(map, point.x, point.z)
}

/// Кольцо, лежащее на земле: точки по кругу радиуса `radius` вокруг
/// `centre`, каждая чуть выше земли под собой. Последняя точка
/// повторяет первую, чтобы ломаная замкнулась.
///
/// Плоский круг на склоне уходил бы под землю с верхней стороны.
pub fn ring_on_ground(map: &Map, centre: Vec3, radius: f32) -> Vec<Vec3> {
    // `ceil` округляет вверх: отрезки выходят не длиннее наибольшего.
    let needed = (TAU * radius / MAX_RING_SEGMENT_LENGTH).ceil() as u32;
    let segments = needed.max(MIN_RING_SEGMENTS);
    let mut points = Vec::new();
    for index in 0..=segments {
        // `TAU` это полный оборот в радианах.
        let angle = TAU * index as f32 / segments as f32;
        let x = centre.x + radius * angle.cos();
        let z = centre.z + radius * angle.sin();
        points.push(Vec3::new(x, ground_height(map, x, z) + GROUND_LIFT, z));
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::{terrain_indices, terrain_positions};
    use sim::fixed::Fixed as SimFixed;
    use sim::map::CellCoord;

    /// Сравнение с допуском в миллиметр.
    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    /// Карта 4 на 4 клетки (8 на 8 м) с холмом: клетка (2, 2) поднята
    /// на 4 м. Её четыре угла на высоте 1 м, остальные на 0: холм это
    /// пирамида над клетками с 1 по 3.
    fn hill_map() -> Map {
        let mut map = Map::new(4, 4);
        map.set_elevation(CellCoord { x: 2, y: 2 }, SimFixed::from_int(4));
        map
    }

    /// Карта 2 на 2 клетки, где все четыре клетки разной высоты:
    ///   y=1:  4  8
    ///   y=0:  0  2
    /// Углы клетки (0, 0): 0 и 1 в ближней строке, 2 и 3,5 в дальней.
    fn uneven_map() -> Map {
        let mut map = Map::new(2, 2);
        map.set_elevation(CellCoord { x: 1, y: 0 }, SimFixed::from_int(2));
        map.set_elevation(CellCoord { x: 0, y: 1 }, SimFixed::from_int(4));
        map.set_elevation(CellCoord { x: 1, y: 1 }, SimFixed::from_int(8));
        map
    }

    #[test]
    fn flat_map_has_zero_height_everywhere() {
        let map = Map::new(4, 4);
        for (x, z) in [(0.0, 0.0), (3.3, -1.7), (8.0, -8.0), (4.0, -4.0)] {
            assert_eq!(ground_height(&map, x, z), 0.0);
        }
    }

    #[test]
    fn height_at_a_corner_is_the_corner_height() {
        let map = uneven_map();
        for corner_y in 0..=2 {
            for corner_x in 0..=2 {
                let x = corner_x as f32 * 2.0;
                let z = -(corner_y as f32 * 2.0);
                assert_eq!(
                    ground_height(&map, x, z),
                    corner_height(&map, corner_x, corner_y),
                    "угол ({corner_x}, {corner_y})"
                );
            }
        }
    }

    #[test]
    fn height_on_an_edge_or_the_diagonal_is_between_its_two_corners() {
        // Клетка (0, 0): ближние углы 0 и 1, дальние 2 и 3,5.
        let map = uneven_map();
        // Середина ближней стороны.
        assert_eq!(ground_height(&map, 1.0, 0.0), 0.5);
        // Середина левой стороны.
        assert_eq!(ground_height(&map, 0.0, -1.0), 1.0);
        // Середина дальней стороны: между 2 и 3,5.
        assert_eq!(ground_height(&map, 1.0, -2.0), 2.75);
        // Центр клетки лежит на диагонали между ближним правым (1)
        // и дальним левым (2) углами.
        assert_eq!(ground_height(&map, 1.0, -1.0), 1.5);
    }

    #[test]
    fn each_side_of_the_diagonal_uses_its_own_triangle() {
        // Клетка (0, 0): ближние углы 0 и 1, дальние 2 и 3,5.
        let map = uneven_map();
        // Четверть пути вправо и вдаль: ближний левый треугольник.
        // 0 + 0,25 * (1 - 0) + 0,25 * (2 - 0).
        assert_eq!(ground_height(&map, 0.5, -0.5), 0.75);
        // Три четверти: дальний правый треугольник.
        // 3,5 + 0,25 * (2 - 3,5) + 0,25 * (1 - 3,5).
        assert_eq!(ground_height(&map, 1.5, -1.5), 2.5);
    }

    #[test]
    fn outside_the_map_the_height_is_zero() {
        // У этой карты все края подняты: за краем всё равно 0.
        let map = uneven_map();
        assert_eq!(ground_height(&map, -0.1, -1.0), 0.0);
        assert_eq!(ground_height(&map, 4.1, -1.0), 0.0);
        assert_eq!(ground_height(&map, 1.0, 0.1), 0.0);
        assert_eq!(ground_height(&map, 1.0, -4.1), 0.0);
        // Ровно на дальнем правом углу карты это ещё карта.
        assert_eq!(ground_height(&map, 4.0, -4.0), 8.0);
    }

    #[test]
    fn height_matches_the_drawn_mesh() {
        // В центре каждого нарисованного треугольника высота равна
        // средней высоте трёх его вершин: поверхность та же самая.
        for map in [uneven_map(), hill_map()] {
            let positions = terrain_positions(&map);
            for triangle in terrain_indices(&map).chunks(3) {
                let a = Vec3::from(positions[triangle[0] as usize]);
                let b = Vec3::from(positions[triangle[1] as usize]);
                let c = Vec3::from(positions[triangle[2] as usize]);
                let centre = (a + b + c) / 3.0;
                let height = ground_height(&map, centre.x, centre.z);
                assert!(close(height, centre.y), "{centre}: {height}");
            }
        }
    }

    #[test]
    fn ground_top_is_the_highest_corner() {
        assert_eq!(ground_top(&Map::new(4, 4)).height, 0.0);
        // Клетка высотой 4 м окружена нулевыми: её углы на высоте 1 м.
        assert_eq!(ground_top(&hill_map()).height, 1.0);
        // Угол карты касается одной клетки высотой 8 м.
        assert_eq!(ground_top(&uneven_map()).height, 8.0);
    }

    fn ray_down_at(x: f32, z: f32) -> Ray3d {
        Ray3d::new(Vec3::new(x, 50.0, z), Dir3::NEG_Y)
    }

    #[test]
    fn on_a_flat_map_the_ray_hits_the_zero_plane() {
        let map = Map::new(4, 4);
        let top = ground_top(&map);
        let direction = Dir3::new(Vec3::new(1.0, -2.0, -0.5)).expect("не ноль");
        let ray = Ray3d::new(Vec3::new(1.0, 10.0, -1.0), direction);
        assert_eq!(ray_ground_point(&map, top, ray), ground_point(ray));
    }

    #[test]
    fn ray_straight_down_stops_at_the_height_of_the_ground() {
        let map = hill_map();
        let top = ground_top(&map);
        // Центр поднятой клетки (5, -5): на диагонали между двумя углами
        // высотой 1 м.
        let point = ray_ground_point(&map, top, ray_down_at(5.0, -5.0)).expect("луч идёт вниз");
        assert!(close(point.y, 1.0), "{point}");
        assert!(close(point.x, 5.0) && close(point.z, -5.0), "{point}");

        // Рядом с холмом земля на высоте 0.
        let point = ray_ground_point(&map, top, ray_down_at(1.0, -1.0)).expect("луч идёт вниз");
        assert!(close(point.y, 0.0), "{point}");
    }

    #[test]
    fn slanted_ray_stops_on_the_near_slope_not_under_the_hill() {
        let map = hill_map();
        let top = ground_top(&map);
        // Луч идёт от камеры вдаль и вниз, в сторону вершины холма.
        // Плоскость высоты 0 он пересёк бы под холмом, в (5, 0, -5).
        let direction = Dir3::new(Vec3::new(0.0, -1.0, -1.0)).expect("не ноль");
        let ray = Ray3d::new(Vec3::new(5.0, 10.0, 5.0), direction);
        assert_eq!(ground_point(ray), Some(Vec3::new(5.0, 0.0, -5.0)));

        let point = ray_ground_point(&map, top, ray).expect("луч идёт вниз");
        // Точка ближе к камере (z больше) и выше нуля.
        assert!(point.z > -5.0 + 0.1, "{point}");
        assert!(point.y > 0.1, "{point}");
        // Она на земле...
        assert!(
            close(point.y, ground_height(&map, point.x, point.z)),
            "{point}"
        );
        // ...и на луче: на столько же ниже начала, на сколько дальше.
        assert!(close(10.0 - point.y, 5.0 - point.z), "{point}");
    }

    #[test]
    fn ray_up_or_along_the_ground_misses_it() {
        let map = hill_map();
        let top = ground_top(&map);
        let up = Ray3d::new(Vec3::new(5.0, 10.0, -5.0), Dir3::Y);
        assert_eq!(ray_ground_point(&map, top, up), None);
        let along = Ray3d::new(Vec3::new(5.0, 10.0, -5.0), Dir3::X);
        assert_eq!(ray_ground_point(&map, top, along), None);
    }

    #[test]
    fn ray_from_below_the_top_of_the_ground_still_finds_it() {
        // Начало луча ниже верха рельефа (8 м), но над землёй под собой.
        let map = uneven_map();
        let top = ground_top(&map);
        let ray = Ray3d::new(Vec3::new(0.5, 3.0, -0.5), Dir3::NEG_Y);
        let point = ray_ground_point(&map, top, ray).expect("луч идёт вниз");
        assert!(close(point.y, 0.75), "{point}");
    }

    #[test]
    fn ring_lies_on_the_ground_around_its_centre() {
        let map = hill_map();
        let centre = Vec3::new(5.0, 0.0, -5.0);
        let ring = ring_on_ground(&map, centre, 1.5);
        // 32 отрезка это 33 точки: последняя замыкает кольцо.
        assert_eq!(ring.len(), 33);
        assert!(ring[0].distance(ring[32]) < 0.001);

        for point in &ring {
            let flat_distance = Vec2::new(point.x - centre.x, point.z - centre.z).length();
            assert!(close(flat_distance, 1.5), "{point}");
            let lift = point.y - ground_height(&map, point.x, point.z);
            assert!(close(lift, GROUND_LIFT), "{point}");
        }
        // Кольцо на холме не плоское: точки на разной высоте.
        let lowest = ring.iter().map(|point| point.y).fold(f32::MAX, f32::min);
        let highest = ring.iter().map(|point| point.y).fold(f32::MIN, f32::max);
        assert!(highest - lowest > 0.1, "{lowest}..{highest}");
    }

    #[test]
    fn big_ring_has_short_segments_and_small_rings_keep_theirs() {
        let mut map = Map::new(64, 64);
        // Холм на пути круга радиуса 40 вокруг (64, 64): точка (104, 64).
        map.set_elevation(CellCoord { x: 52, y: 32 }, SimFixed::from_int(4));
        let centre = Vec3::new(64.0, 0.0, -64.0);
        let ring = ring_on_ground(&map, centre, 40.0);
        for pair in ring.windows(2) {
            let flat = Vec2::new(pair[1].x - pair[0].x, pair[1].z - pair[0].z);
            assert!(flat.length() <= 2.001, "{pair:?}");
        }
        for point in &ring {
            let lift = point.y - ground_height(&map, point.x, point.z);
            assert!(close(lift, GROUND_LIFT), "{point}");
        }
        assert!(ring.iter().any(|point| point.y > 0.5));

        // До 10 м точек столько же, сколько было всегда.
        for radius in [0.3, 1.6, 10.0] {
            assert_eq!(ring_on_ground(&map, centre, radius).len(), 33);
        }
    }

    #[test]
    fn on_ground_keeps_x_and_z_and_takes_the_ground_height() {
        let map = hill_map();
        assert_eq!(
            on_ground(&map, Vec3::new(5.0, 77.0, -5.0)),
            Vec3::new(5.0, 1.0, -5.0)
        );
    }
}
