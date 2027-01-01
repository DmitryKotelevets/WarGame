//! Земля и препятствия: карта симуляции, нарисованная в сцене.
//!
//! Карта (`sim::map::Map`) это сетка клеток, у клетки одна высота.
//! Рисуется она одной сеткой треугольников: вершины стоят в углах клеток,
//! а высота вершины это среднее высот клеток, которые этого угла
//! касаются. Земля получается гладкой. Рисовать каждую клетку плоской
//! площадкой было бы точнее, но между клетками разной высоты пришлось бы
//! ставить стенки, и холм выглядел бы лестницей.
//!
//! Высокая стена это серый блок, стоящий на высоте своей клетки. Низкая
//! стенка это блок по пояс бойцу, тоже во всю клетку: тонкая честно
//! не показала бы, где упрётся отряд. Кусты это несколько приплюснутых
//! шаров, ниже бойца, чтобы отряд в них было видно.
//!
//! Высоту этой же поверхности в любой точке считает модуль
//! `ground_height`: по ней встают кубы, кольца и точка под курсором.
//!
//! Оси (решение № 31): точка симуляции (x, y) это точка Bevy
//! (x, высота, -y). Угол клетки (0, 0) лежит в начале координат, поэтому
//! карта занимает x от 0 до ширины и z от минус глубины до 0.
//!
//! Здесь `Fixed` симуляции становится `f32` только для рисования.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use sim::map::{CELL_SIZE, CellCoord, CellObject, Map};

use crate::ground_height::ground_height;
use crate::simulation::SimWorld;
use crate::unit_view::fixed_to_f32;

/// Цвет земли: приглушённый зелёный.
const GROUND_COLOR: Color = Color::srgb(0.35, 0.45, 0.30);

/// Цвет высокой стены: серый камень.
const OBSTACLE_COLOR: Color = Color::srgb(0.45, 0.45, 0.48);

/// Высота блока в метрах. Равна стороне клетки: блок это куб.
const OBSTACLE_HEIGHT: f32 = CELL_SIZE as f32;

/// Цвет низкой стенки: мешки с песком.
const LOW_WALL_COLOR: Color = Color::srgb(0.70, 0.60, 0.40);

/// Высота низкой стенки в метрах. Меньше метра: на этой высоте рисуются
/// выстрелы, и они проходят над стенкой.
const LOW_WALL_HEIGHT: f32 = 0.8;

/// Цвет кустов: темнее земли.
const BUSH_COLOR: Color = Color::srgb(0.13, 0.27, 0.10);

/// Шары, из которых сложены кусты одной клетки: сдвиг от центра клетки
/// по x и z Bevy, радиус и высота над землёй, всё в метрах. Ни один
/// не выходит за клетку.
const BUSH_BALLS: [(f32, f32, f32, f32); 5] = [
    (-0.50, -0.45, 0.45, 0.80),
    (0.45, -0.50, 0.50, 0.65),
    (0.05, 0.05, 0.40, 0.55),
    (-0.45, 0.50, 0.50, 0.70),
    (0.50, 0.45, 0.45, 0.90),
];

/// Прямоугольник карты на земле, в метрах.
///
/// В осях Bevy карта занимает x от 0 до `width` и z от `-depth` до 0.
/// Им ограничены панорама камеры и приказы игрока.
#[derive(Resource, Clone, Copy, PartialEq, Debug)]
pub struct GroundRect {
    /// Размер по оси x.
    pub width: f32,
    /// Размер по оси y симуляции, в Bevy это ось z со знаком минус.
    pub depth: f32,
}

/// Прямоугольник, который занимает карта.
pub fn ground_rect(map: &Map) -> GroundRect {
    // Размер карты не больше 1024 клеток: такие числа `f32` хранит точно.
    let cell_size = CELL_SIZE as f32;
    GroundRect {
        width: map.size_x() as f32 * cell_size,
        depth: map.size_y() as f32 * cell_size,
    }
}

/// Центр карты на высоте 0, в координатах Bevy.
pub fn center(rect: &GroundRect) -> Vec3 {
    Vec3::new(rect.width / 2.0, 0.0, -rect.depth / 2.0)
}

/// Лежит ли точка Bevy над прямоугольником карты. Высота не важна.
pub fn contains(rect: &GroundRect, point: Vec3) -> bool {
    point.x >= 0.0 && point.x <= rect.width && point.z <= 0.0 && point.z >= -rect.depth
}

/// Высота земли в углу клеток, в метрах.
///
/// Угол (`corner_x`, `corner_y`) это левый нижний угол клетки с теми же
/// номерами; углов в каждом направлении на один больше, чем клеток.
/// Угла касаются до четырёх клеток: посреди карты четыре, на краю две,
/// в углу карты одна. Высота угла это их среднее.
pub fn corner_height(map: &Map, corner_x: u32, corner_y: u32) -> f32 {
    let mut sum = 0.0;
    let mut count = 0.0;
    // Клетки слева и справа от угла, ниже и выше него. `checked_sub`
    // возвращает `None` вместо отрицательного числа: левее угла 0
    // клеток нет.
    for x in [corner_x.checked_sub(1), Some(corner_x)] {
        for y in [corner_y.checked_sub(1), Some(corner_y)] {
            let (Some(x), Some(y)) = (x, y) else {
                continue;
            };
            let cell = CellCoord { x, y };
            // За правым и верхним краем карты клеток тоже нет.
            if map.contains(cell) {
                sum += fixed_to_f32(map.elevation(cell));
                count += 1.0;
            }
        }
    }
    assert!(
        count > 0.0,
        "corner_height: corner ({corner_x}, {corner_y}) touches no cell of the map"
    );
    sum / count
}

/// Положения вершин земли: по одной на каждый угол клеток, строка
/// за строкой от y = 0. Вершина угла (x, y) имеет номер
/// `y * (size_x + 1) + x`.
pub fn terrain_positions(map: &Map) -> Vec<[f32; 3]> {
    let cell_size = CELL_SIZE as f32;
    let mut positions = Vec::new();
    for corner_y in 0..=map.size_y() {
        for corner_x in 0..=map.size_x() {
            positions.push([
                corner_x as f32 * cell_size,
                corner_height(map, corner_x, corner_y),
                -(corner_y as f32 * cell_size),
            ]);
        }
    }
    positions
}

/// Треугольники земли: тройки номеров вершин, по два треугольника
/// на клетку.
///
/// Вершины каждого треугольника идут против часовой стрелки, если
/// смотреть сверху: так Bevy понимает, что лицевая сторона обращена
/// вверх. Изнанку он не рисует.
pub fn terrain_indices(map: &Map) -> Vec<u32> {
    let row = map.size_x() + 1;
    let mut indices = Vec::new();
    for y in 0..map.size_y() {
        for x in 0..map.size_x() {
            // Четыре угла клетки: ближние к камере (near) и дальние (far).
            let near_left = y * row + x;
            let near_right = near_left + 1;
            let far_left = near_left + row;
            let far_right = far_left + 1;
            indices.extend([near_left, near_right, far_left]);
            indices.extend([near_right, far_right, far_left]);
        }
    }
    indices
}

/// Сетка земли для карты.
pub fn terrain_mesh(map: &Map) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, terrain_positions(map))
    .with_inserted_indices(Indices::U32(terrain_indices(map)));
    // Нормаль это направление «от поверхности»: по ней считается, как
    // вершину освещает солнце. Bevy выводит нормали из треугольников;
    // у вершины, общей для нескольких треугольников, нормаль усредняется,
    // и склон выглядит гладким.
    mesh.compute_normals();
    mesh
}

/// Центр блока высотой `height`, в координатах Bevy: над центром клетки,
/// низ блока на высоте клетки.
pub fn block_position(map: &Map, cell: CellCoord, height: f32) -> Vec3 {
    let cell_center = map.cell_center(cell);
    let elevation = fixed_to_f32(map.elevation(cell));
    Vec3::new(
        fixed_to_f32(cell_center.x),
        elevation + height / 2.0,
        -fixed_to_f32(cell_center.y),
    )
}

/// Где и какого размера шары кустов на клетке. Центр шара лежит на земле,
/// видна верхняя половина.
pub fn bush_transforms(map: &Map, cell: CellCoord) -> Vec<Transform> {
    let cell_center = map.cell_center(cell);
    let mut transforms = Vec::new();
    for (aside_x, aside_z, radius, height) in BUSH_BALLS {
        let x = fixed_to_f32(cell_center.x) + aside_x;
        let z = -fixed_to_f32(cell_center.y) + aside_z;
        transforms.push(
            Transform::from_xyz(x, ground_height(map, x, z), z)
                .with_scale(Vec3::new(radius, height, radius)),
        );
    }
    transforms
}

/// Клетки высоких стен, строка за строкой от y = 0.
pub fn obstacle_cells(map: &Map) -> Vec<CellCoord> {
    let mut cells = cells_with(map, CellObject::None);
    cells.retain(|cell| !map.is_passable(*cell));
    cells
}

/// Клетки, на которых стоит `object`, строка за строкой от y = 0.
pub fn cells_with(map: &Map, object: CellObject) -> Vec<CellCoord> {
    let mut cells = Vec::new();
    for y in 0..map.size_y() {
        for x in 0..map.size_x() {
            let cell = CellCoord { x, y };
            if map.object(cell) == object {
                cells.push(cell);
            }
        }
    }
    cells
}

/// Создаёт землю, стены, стенки и кусты. Выполняется один раз при запуске:
/// они во время игры пока не меняются (до вехи 10), а остовы рисует
/// `wreck_view.rs`.
pub fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    sim_world: Res<SimWorld>,
) {
    let map = &sim_world.world.map;

    commands.spawn((
        Mesh3d(meshes.add(terrain_mesh(map))),
        MeshMaterial3d(materials.add(GROUND_COLOR)),
    ));

    // Сетка и материал блока одни на все блоки: `clone()` копирует только
    // ссылку на них (`Handle`), а не сами данные.
    let cell_size = CELL_SIZE as f32;
    let obstacle_mesh = meshes.add(Cuboid::new(cell_size, OBSTACLE_HEIGHT, cell_size));
    let obstacle_material = materials.add(OBSTACLE_COLOR);
    for cell in obstacle_cells(map) {
        commands.spawn((
            Mesh3d(obstacle_mesh.clone()),
            MeshMaterial3d(obstacle_material.clone()),
            Transform::from_translation(block_position(map, cell, OBSTACLE_HEIGHT)),
        ));
    }

    let low_wall_mesh = meshes.add(Cuboid::new(cell_size, LOW_WALL_HEIGHT, cell_size));
    let low_wall_material = materials.add(LOW_WALL_COLOR);
    for cell in cells_with(map, CellObject::LowWall) {
        commands.spawn((
            Mesh3d(low_wall_mesh.clone()),
            MeshMaterial3d(low_wall_material.clone()),
            Transform::from_translation(block_position(map, cell, LOW_WALL_HEIGHT)),
        ));
    }

    // Шар радиусом 1: настоящий размер задаёт масштаб каждого куста.
    let bush_mesh = meshes.add(Sphere::new(1.0));
    let bush_material = materials.add(BUSH_COLOR);
    for cell in cells_with(map, CellObject::Bushes) {
        for transform in bush_transforms(map, cell) {
            commands.spawn((
                Mesh3d(bush_mesh.clone()),
                MeshMaterial3d(bush_material.clone()),
                transform,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::fixed::Fixed as SimFixed;

    /// Карта, где у каждой клетки своя высота в метрах: список троек
    /// (x, y, высота). Остальные клетки на высоте 0.
    fn map_with_heights(size_x: u32, size_y: u32, heights: &[(u32, u32, i32)]) -> Map {
        let mut map = Map::new(size_x, size_y);
        for &(x, y, height) in heights {
            map.set_elevation(CellCoord { x, y }, SimFixed::from_int(height));
        }
        map
    }

    // Сравнение `f32` через `==` в этих тестах законно: высоты целые,
    // а суммы и деление на 1, 2 и 4 хранятся точно.

    #[test]
    fn ground_rect_is_the_map_size_in_metres() {
        // Клетка 2 на 2 метра.
        let rect = ground_rect(&Map::new(16, 8));
        assert_eq!(
            rect,
            GroundRect {
                width: 32.0,
                depth: 16.0
            }
        );
        assert_eq!(center(&rect), Vec3::new(16.0, 0.0, -8.0));
    }

    #[test]
    fn rect_contains_points_inside_and_on_the_border_only() {
        let rect = GroundRect {
            width: 32.0,
            depth: 16.0,
        };
        assert!(contains(&rect, Vec3::new(1.0, 0.0, -1.0)));
        assert!(contains(&rect, Vec3::ZERO));
        assert!(contains(&rect, Vec3::new(32.0, 0.0, -16.0)));
        // Высота точки не важна.
        assert!(contains(&rect, Vec3::new(5.0, 9.0, -5.0)));

        assert!(!contains(&rect, Vec3::new(-0.1, 0.0, -1.0)));
        assert!(!contains(&rect, Vec3::new(32.1, 0.0, -1.0)));
        assert!(!contains(&rect, Vec3::new(1.0, 0.0, 0.1)));
        assert!(!contains(&rect, Vec3::new(1.0, 0.0, -16.1)));
    }

    #[test]
    fn flat_map_has_zero_height_at_every_corner() {
        let map = Map::new(3, 2);
        for corner_y in 0..=2 {
            for corner_x in 0..=3 {
                assert_eq!(corner_height(&map, corner_x, corner_y), 0.0);
            }
        }
    }

    #[test]
    fn corner_height_is_the_average_of_the_cells_around_it() {
        // Высоты клеток:   y=1:  4  8
        //                  y=0:  0  2
        let map = map_with_heights(2, 2, &[(1, 0, 2), (0, 1, 4), (1, 1, 8)]);

        // Угол карты касается одной клетки.
        assert_eq!(corner_height(&map, 0, 0), 0.0);
        assert_eq!(corner_height(&map, 2, 0), 2.0);
        assert_eq!(corner_height(&map, 0, 2), 4.0);
        assert_eq!(corner_height(&map, 2, 2), 8.0);
        // Край карты: две клетки.
        assert_eq!(corner_height(&map, 1, 0), 1.0);
        assert_eq!(corner_height(&map, 0, 1), 2.0);
        assert_eq!(corner_height(&map, 2, 1), 5.0);
        assert_eq!(corner_height(&map, 1, 2), 6.0);
        // Середина: все четыре.
        assert_eq!(corner_height(&map, 1, 1), 3.5);
    }

    #[test]
    fn positions_cover_the_map_from_the_origin_to_the_far_corner() {
        let map = map_with_heights(2, 3, &[(1, 2, 6)]);
        let positions = terrain_positions(&map);
        // Углов на один больше, чем клеток: 3 на 4.
        assert_eq!(positions.len(), 12);
        assert_eq!(positions[0], [0.0, 0.0, 0.0]);
        // Конец первой строки: x = 2 клетки по 2 метра.
        assert_eq!(positions[2], [4.0, 0.0, 0.0]);
        // Начало второй строки: y симуляции растёт, z Bevy убывает.
        assert_eq!(positions[3], [0.0, 0.0, -2.0]);
        // Дальний правый угол касается только клетки (1, 2) высотой 6.
        assert_eq!(positions[11], [4.0, 6.0, -6.0]);
    }

    #[test]
    fn every_cell_gives_two_triangles_facing_up() {
        let map = Map::new(2, 3);
        let positions = terrain_positions(&map);
        let indices = terrain_indices(&map);
        assert_eq!(indices.len(), 2 * 3 * 2 * 3);
        // Первая клетка: углы 0 и 1 в ближней строке, 3 и 4 в дальней.
        assert_eq!(indices[..6], [0, 1, 3, 1, 4, 3]);

        // Каждый треугольник обращён вверх: его нормаль (векторное
        // произведение двух сторон) смотрит в +Y.
        for triangle in indices.chunks(3) {
            let a = Vec3::from(positions[triangle[0] as usize]);
            let b = Vec3::from(positions[triangle[1] as usize]);
            let c = Vec3::from(positions[triangle[2] as usize]);
            let normal = (b - a).cross(c - a);
            assert!(normal.y > 0.0, "{triangle:?}: {normal}");
        }
    }

    #[test]
    fn mesh_has_a_vertex_and_a_normal_for_every_corner() {
        let map = map_with_heights(2, 3, &[(0, 0, 1)]);
        let mesh = terrain_mesh(&map);
        assert_eq!(mesh.count_vertices(), 12);
        let indices = mesh.indices().expect("у сетки есть номера вершин");
        assert_eq!(indices.len(), 36);
        let normals = mesh
            .attribute(Mesh::ATTRIBUTE_NORMAL)
            .expect("нормали посчитаны");
        assert_eq!(normals.len(), 12);
    }

    #[test]
    fn obstacles_are_the_impassable_cells_in_row_order() {
        let mut map = Map::new(4, 3);
        map.set_passable(CellCoord { x: 3, y: 2 }, false);
        map.set_passable(CellCoord { x: 1, y: 0 }, false);
        assert_eq!(
            obstacle_cells(&map),
            vec![CellCoord { x: 1, y: 0 }, CellCoord { x: 3, y: 2 }]
        );
        assert!(obstacle_cells(&Map::new(4, 3)).is_empty());
    }

    #[test]
    fn obstacle_stands_on_its_cell() {
        let map = map_with_heights(4, 3, &[(3, 2, 5)]);
        // Клетка (1, 0) на высоте 0: центр в (3, 1), блок высотой 2 м.
        assert_eq!(
            block_position(&map, CellCoord { x: 1, y: 0 }, OBSTACLE_HEIGHT),
            Vec3::new(3.0, 1.0, -1.0)
        );
        // Клетка (3, 2) поднята на 5 м: блок стоит на ней.
        assert_eq!(
            block_position(&map, CellCoord { x: 3, y: 2 }, OBSTACLE_HEIGHT),
            Vec3::new(7.0, 6.0, -5.0)
        );
    }

    #[test]
    fn low_walls_and_bushes_are_not_drawn_as_high_walls() {
        let mut map = Map::new(4, 3);
        let wall = CellCoord { x: 0, y: 0 };
        let low_wall = CellCoord { x: 1, y: 0 };
        let bushes = CellCoord { x: 2, y: 1 };
        map.set_passable(wall, false);
        map.set_object(low_wall, CellObject::LowWall);
        map.set_object(bushes, CellObject::Bushes);
        assert_eq!(obstacle_cells(&map), vec![wall]);
        assert_eq!(cells_with(&map, CellObject::LowWall), vec![low_wall]);
        assert_eq!(cells_with(&map, CellObject::Bushes), vec![bushes]);
    }

    #[test]
    fn low_wall_stands_on_its_cell_below_the_shots() {
        let map = map_with_heights(4, 3, &[(3, 2, 5)]);
        let cell = CellCoord { x: 3, y: 2 };
        let center = block_position(&map, cell, LOW_WALL_HEIGHT);
        assert_eq!(center, Vec3::new(7.0, 5.4, -5.0));
        let shot = crate::unit_view::standing_position(&Map::new(4, 3), map.cell_center(cell));
        assert!(LOW_WALL_HEIGHT < shot.y);
    }

    #[test]
    fn bushes_stand_on_the_ground_inside_their_cell_and_below_a_soldier() {
        // Клетка (1, 1) на склоне: занимает x от 2 до 4 и z от -4 до -2.
        let map = map_with_heights(4, 3, &[(2, 1, 4)]);
        for ball in bush_transforms(&map, CellCoord { x: 1, y: 1 }) {
            let (place, size) = (ball.translation, ball.scale);
            assert_eq!(place.y, ground_height(&map, place.x, place.z));
            assert!(place.x - size.x >= 2.0 && place.x + size.x <= 4.0);
            assert!(place.z - size.z >= -4.0 && place.z + size.z <= -2.0);
            assert!(size.y < crate::soldier_view::SOLDIER_HEIGHT);
        }
    }

    #[test]
    fn client_map_file_is_a_valid_map_with_walls_and_hills() {
        let text = include_str!("../../../maps/field_big.txt");
        let map = sim::map_text::parse_map(text).expect("файл карты из репозитория правильный");
        assert_eq!(
            ground_rect(&map),
            GroundRect {
                width: 128.0,
                depth: 128.0
            }
        );
        assert!(!obstacle_cells(&map).is_empty());
        // Вершина ближнего холма: клетка (47, 30) поднята на шесть
        // полуметров.
        assert_eq!(fixed_to_f32(map.elevation(CellCoord { x: 47, y: 30 })), 3.0);
        // Вершина дальнего холма: клетка (16, 46), девять полуметров.
        assert_eq!(fixed_to_f32(map.elevation(CellCoord { x: 16, y: 46 })), 4.5);
    }
}
