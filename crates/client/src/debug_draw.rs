//! Отладочные слои: какие включены, и два из них: сетка клеток карты
//! и пути юнитов.
//!
//! Слои нужны, чтобы глазами проверять поиск пути и движение: видно,
//! по каким клеткам считает симуляция и куда на самом деле ведёт путь.
//! Это не интерфейс игрока. Клавиши:
//! - `G`: сетка клеток;
//! - `P`: пути юнитов;
//! - `L`: линии целей, `C`: радиусы, `U`: состояние над юнитом. Эти три
//!   слоя рисует `combat_debug.rs`;
//! - `B`: секторы брони и попадания в неё (`armor_debug.rs`);
//! - `K`: укрытие отрядов и клетки под курсором (`cover_debug.rs`).
//!
//! При запуске все слои выключены. Симуляцию слои не трогают: клиент
//! только читает карту (`World::map`) и пути (`Unit::path`).
//!
//! Нарисовано отладочными линиями, как кольца выделения и маркер
//! приказа. Линии лежат на рельефе:
//! - линия сетки идёт через углы клеток, а между соседними углами земля
//!   и сама нарисована прямым отрезком;
//! - линия пути между двумя точками делится на короткие куски, и каждая
//!   точка ставится на землю: длинная прямая иначе ушла бы под холм.
//!
//! Сетка рисуется целиком и заново каждый кадр. Для карты 32 на 32 это
//! незаметно; для карты в сотни клеток по стороне понадобится рисовать
//! только клетки рядом с камерой.

use bevy::prelude::*;
use sim::map::{CELL_SIZE, Map};
use sim::vec2::Vec2Fixed;

use crate::ground_height::{GROUND_LIFT, ground_height, ring_on_ground};
use crate::simulation::SimWorld;
use crate::terrain::corner_height;
use crate::unit_view::fixed_to_f32;

/// Цвет сетки: белый, почти прозрачный, чтобы не спорить с землёй.
const GRID_COLOR: Color = Color::srgba(1.0, 1.0, 1.0, 0.25);

/// Цвет путей: жёлтый. Зелёным нарисованы кольца выделения и маркер
/// приказа, с ними путь путаться не должен.
const PATH_COLOR: Color = Color::srgb(1.0, 0.9, 0.1);

/// Радиус кольца в точке пути, метры.
const PATH_POINT_RADIUS: f32 = 0.3;

/// Наибольшая длина куска линии пути, метры. Короче куски: линия точнее
/// повторяет рельеф, но точек больше.
const PATH_PIECE_LENGTH: f32 = 1.0;

/// Какие отладочные слои включены.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct DebugDraw {
    /// Сетка клеток карты.
    pub grid: bool,
    /// Пути юнитов.
    pub paths: bool,
    /// Линии от юнитов к их целям.
    pub targets: bool,
    /// Круги дальности оружия и предела погони.
    pub circles: bool,
    /// Подписи с состоянием над юнитами.
    pub labels: bool,
    /// Секторы брони вокруг машин и отметки попаданий.
    pub armor: bool,
    /// Укрытие вокруг отрядов и у клетки под курсором.
    pub cover: bool,
}

/// Переключает слои клавишами. Работает каждый кадр.
///
/// `just_pressed` верно только в том кадре, когда клавишу нажали:
/// удержание слой не переключает.
pub fn toggle(keys: Res<ButtonInput<KeyCode>>, mut debug_draw: ResMut<DebugDraw>) {
    if keys.just_pressed(KeyCode::KeyG) {
        debug_draw.grid = !debug_draw.grid;
    }
    if keys.just_pressed(KeyCode::KeyP) {
        debug_draw.paths = !debug_draw.paths;
    }
    if keys.just_pressed(KeyCode::KeyL) {
        debug_draw.targets = !debug_draw.targets;
    }
    if keys.just_pressed(KeyCode::KeyC) {
        debug_draw.circles = !debug_draw.circles;
    }
    if keys.just_pressed(KeyCode::KeyU) {
        debug_draw.labels = !debug_draw.labels;
    }
    if keys.just_pressed(KeyCode::KeyB) {
        debug_draw.armor = !debug_draw.armor;
    }
    if keys.just_pressed(KeyCode::KeyK) {
        debug_draw.cover = !debug_draw.cover;
    }
}

/// Точка на земле под точкой Bevy (`x`, `z`), приподнятая на
/// `GROUND_LIFT`, чтобы линия не мерцала.
pub fn lifted_point(map: &Map, x: f32, z: f32) -> Vec3 {
    Vec3::new(x, ground_height(map, x, z) + GROUND_LIFT, z)
}

/// Точка симуляции как точка Bevy на земле, приподнятая на `GROUND_LIFT`.
/// Ось y симуляции это -z Bevy (решение № 31).
fn lifted_sim_point(map: &Map, point: Vec2Fixed) -> Vec3 {
    lifted_point(map, fixed_to_f32(point.x), -fixed_to_f32(point.y))
}

/// Угол клеток (`corner_x`, `corner_y`) как точка Bevy на земле,
/// приподнятая на `GROUND_LIFT`. Высота берётся у угла, а не у точки:
/// это ровно вершина нарисованной земли.
fn corner_point(map: &Map, corner_x: u32, corner_y: u32) -> Vec3 {
    let cell_size = CELL_SIZE as f32;
    Vec3::new(
        corner_x as f32 * cell_size,
        corner_height(map, corner_x, corner_y) + GROUND_LIFT,
        -(corner_y as f32) * cell_size,
    )
}

/// Линии сетки: каждая это ломаная через углы клеток.
///
/// Сначала идут линии вдоль оси x (по одной на каждую границу рядов,
/// от y = 0), потом линии вдоль оси y (по одной на каждую границу
/// столбцов, от x = 0). Границ в каждом направлении на одну больше,
/// чем клеток.
pub fn grid_lines(map: &Map) -> Vec<Vec<Vec3>> {
    let mut lines = Vec::new();
    for corner_y in 0..=map.size_y() {
        let mut line = Vec::new();
        for corner_x in 0..=map.size_x() {
            line.push(corner_point(map, corner_x, corner_y));
        }
        lines.push(line);
    }
    for corner_x in 0..=map.size_x() {
        let mut line = Vec::new();
        for corner_y in 0..=map.size_y() {
            line.push(corner_point(map, corner_x, corner_y));
        }
        lines.push(line);
    }
    lines
}

/// Линия пути юнита: ломаная от его позиции через все точки пути,
/// лежащая на земле. Пустой путь: пустой список, рисовать нечего.
///
/// Отрезок между двумя точками пути делится на куски не длиннее
/// `PATH_PIECE_LENGTH`. Каждая точка пути попадает в линию как есть.
pub fn path_line(map: &Map, position: Vec2Fixed, path: &[Vec2Fixed]) -> Vec<Vec3> {
    if path.is_empty() {
        return Vec::new();
    }

    let mut line = vec![lifted_sim_point(map, position)];
    // Начало очередного отрезка: его x и z в координатах Bevy.
    let mut from_x = fixed_to_f32(position.x);
    let mut from_z = -fixed_to_f32(position.y);
    for point in path {
        let to_x = fixed_to_f32(point.x);
        let to_z = -fixed_to_f32(point.y);
        // Длина отрезка по земле, без учёта высоты.
        let length = Vec2::new(to_x - from_x, to_z - from_z).length();
        // На сколько кусков делить: округление вверх, но не меньше
        // одного (отрезок нулевой длины это одна точка).
        let pieces = (length / PATH_PIECE_LENGTH).ceil().max(1.0) as u32;
        for piece in 1..=pieces {
            // Доля отрезка от 0 до 1; последняя точка это сама точка пути.
            let fraction = piece as f32 / pieces as f32;
            let x = from_x + (to_x - from_x) * fraction;
            let z = from_z + (to_z - from_z) * fraction;
            line.push(lifted_point(map, x, z));
        }
        from_x = to_x;
        from_z = to_z;
    }
    line
}

/// Рисует сетку, если слой включён. Работает каждый кадр.
pub fn draw_grid(debug_draw: Res<DebugDraw>, sim_world: Res<SimWorld>, mut gizmos: Gizmos) {
    if !debug_draw.grid {
        return;
    }
    for line in grid_lines(&sim_world.world.map) {
        // `linestrip` соединяет точки отрезками по порядку.
        gizmos.linestrip(line, GRID_COLOR);
    }
}

/// Рисует пути всех юнитов, если слой включён. Работает каждый кадр.
///
/// Линия начинается в позиции юнита в симуляции, а не там, где нарисован
/// куб: они расходятся меньше чем на шаг юнита, и это место скрыто кубом.
pub fn draw_paths(debug_draw: Res<DebugDraw>, sim_world: Res<SimWorld>, mut gizmos: Gizmos) {
    if !debug_draw.paths {
        return;
    }
    let map = &sim_world.world.map;
    for unit in sim_world.world.units.iter() {
        if unit.path.is_empty() {
            continue;
        }
        gizmos.linestrip(path_line(map, unit.position, &unit.path), PATH_COLOR);
        // Кольцо в каждой точке пути: видно, где юнит повернёт
        // и где остановится.
        for point in &unit.path {
            let centre = lifted_sim_point(map, *point);
            gizmos.linestrip(ring_on_ground(map, centre, PATH_POINT_RADIUS), PATH_COLOR);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::fixed::Fixed as SimFixed;
    use sim::map::CellCoord;

    /// Сравнение с допуском в миллиметр.
    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    /// Совпадают ли две точки с допуском в миллиметр по каждой оси.
    fn close_points(a: Vec3, b: Vec3) -> bool {
        close(a.x, b.x) && close(a.y, b.y) && close(a.z, b.z)
    }

    /// Карта 3 на 2 клетки (6 на 4 м), клетка (1, 1) поднята на 4 м.
    fn small_map_with_a_hill() -> Map {
        let mut map = Map::new(3, 2);
        map.set_elevation(CellCoord { x: 1, y: 1 }, SimFixed::from_int(4));
        map
    }

    /// Карта 8 на 8 клеток (16 на 16 м) с холмом посередине.
    fn hill_map() -> Map {
        let mut map = Map::new(8, 8);
        map.set_elevation(CellCoord { x: 4, y: 4 }, SimFixed::from_int(4));
        map
    }

    #[test]
    fn grid_has_a_line_for_every_cell_border() {
        let map = small_map_with_a_hill();
        let lines = grid_lines(&map);

        // Три границы рядов (y = 0, 1, 2) и четыре границы столбцов.
        assert_eq!(lines.len(), 3 + 4);
        // В линии вдоль x точек на одну больше, чем клеток по x.
        for line in &lines[..3] {
            assert_eq!(line.len(), 4);
        }
        // В линии вдоль y на одну больше, чем клеток по y.
        for line in &lines[3..] {
            assert_eq!(line.len(), 3);
        }
    }

    #[test]
    fn grid_lines_reach_the_corners_of_the_map() {
        let map = Map::new(3, 2);
        let lines = grid_lines(&map);
        let lift = GROUND_LIFT;

        // Первая линия вдоль x: ближний край карты, z = 0.
        assert_eq!(lines[0][0], Vec3::new(0.0, lift, 0.0));
        assert_eq!(lines[0][3], Vec3::new(6.0, lift, 0.0));
        // Последняя линия вдоль x: дальний край, z = -4.
        assert_eq!(lines[2][0], Vec3::new(0.0, lift, -4.0));
        assert_eq!(lines[2][3], Vec3::new(6.0, lift, -4.0));
        // Первая и последняя линии вдоль y: левый и правый края.
        assert_eq!(lines[3][0], Vec3::new(0.0, lift, 0.0));
        assert_eq!(lines[3][2], Vec3::new(0.0, lift, -4.0));
        assert_eq!(lines[6][0], Vec3::new(6.0, lift, 0.0));
        assert_eq!(lines[6][2], Vec3::new(6.0, lift, -4.0));
    }

    #[test]
    fn grid_points_lie_on_the_corners_of_the_ground() {
        let map = small_map_with_a_hill();
        let lines = grid_lines(&map);

        // Линии вдоль x: линия номер `corner_y`, точка номер `corner_x`.
        for corner_y in 0..=2u32 {
            for corner_x in 0..=3u32 {
                let point = lines[corner_y as usize][corner_x as usize];
                let expected = corner_height(&map, corner_x, corner_y) + GROUND_LIFT;
                assert!(close(point.y, expected), "{corner_x}, {corner_y}");
                // Та же точка есть в линии вдоль y.
                let same = lines[3 + corner_x as usize][corner_y as usize];
                assert_eq!(point, same);
            }
        }
        // Холм действительно поднял углы: угол (1, 1) касается клеток
        // высоты 0, 0, 0 и 4, его высота 1.
        assert!(close(lines[1][1].y, 1.0 + GROUND_LIFT));
    }

    #[test]
    fn unit_without_a_path_has_no_line() {
        let map = Map::new(8, 8);
        assert!(path_line(&map, Vec2Fixed::from_ints(3, 3), &[]).is_empty());
    }

    #[test]
    fn path_line_goes_from_the_unit_through_every_path_point() {
        let map = Map::new(8, 8);
        let position = Vec2Fixed::from_ints(1, 1);
        // Два отрезка: 4 м вправо, потом 3 м от камеры.
        let path = [Vec2Fixed::from_ints(5, 1), Vec2Fixed::from_ints(5, 4)];
        let line = path_line(&map, position, &path);

        // Начало, четыре куска по метру, три куска по метру.
        assert_eq!(line.len(), 1 + 4 + 3);
        let lift = GROUND_LIFT;
        assert!(close_points(line[0], Vec3::new(1.0, lift, -1.0)));
        // Первая точка пути стоит в линии как есть: поворот не срезан.
        assert!(close_points(line[4], Vec3::new(5.0, lift, -1.0)));
        assert!(close_points(line[7], Vec3::new(5.0, lift, -4.0)));
        // Куски не длиннее положенного.
        for pair in line.windows(2) {
            let length = (pair[1] - pair[0]).length();
            assert!(length <= PATH_PIECE_LENGTH + 0.001, "{length}");
        }
    }

    #[test]
    fn path_line_follows_the_ground_over_a_hill() {
        let map = hill_map();
        // Прямой путь через холм: от (1, 9) до (15, 9), клетка холма
        // (4, 4) это x и y от 8 до 10.
        let position = Vec2Fixed::from_ints(1, 9);
        let path = [Vec2Fixed::from_ints(15, 9)];
        let line = path_line(&map, position, &path);

        let mut highest = 0.0_f32;
        for point in &line {
            let expected = ground_height(&map, point.x, point.z) + GROUND_LIFT;
            assert!(close(point.y, expected), "{point:?}");
            highest = highest.max(point.y);
        }
        // Линия поднялась на холм, а не прошла под ним.
        assert!(highest > 0.5, "{highest}");
    }

    #[test]
    fn path_point_equal_to_the_position_gives_one_piece() {
        // Отрезок нулевой длины не должен ни делить на ноль, ни пропасть.
        let map = Map::new(8, 8);
        let position = Vec2Fixed::from_ints(3, 3);
        let line = path_line(&map, position, &[position]);
        assert_eq!(line.len(), 2);
        assert!(close_points(line[0], line[1]));
    }

    /// Приложение Bevy без окна и без плагинов: только клавиши, ресурс
    /// слоёв и система переключения.
    fn test_app() -> App {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<DebugDraw>()
            .add_systems(Update, toggle);
        app
    }

    /// Кадр, в начале которого нажата клавиша. Клавиша остаётся
    /// зажатой: отпускает её тест сам.
    fn frame_with_new_press(app: &mut App, key: KeyCode) {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
        app.update();
        // Стираем «только что нажата», как плагин ввода в начале кадра.
        // Сама клавиша остаётся зажатой.
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .clear();
    }

    fn release(app: &mut App, key: KeyCode) {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(key);
    }

    fn layers(app: &App) -> DebugDraw {
        *app.world().resource::<DebugDraw>()
    }

    #[test]
    fn both_layers_are_off_at_start() {
        let mut app = test_app();
        app.update();
        assert_eq!(
            layers(&app),
            DebugDraw {
                grid: false,
                paths: false,
                targets: false,
                circles: false,
                labels: false,
                armor: false,
                cover: false,
            }
        );
    }

    #[test]
    fn g_toggles_the_grid_and_p_toggles_the_paths() {
        let mut app = test_app();

        frame_with_new_press(&mut app, KeyCode::KeyG);
        release(&mut app, KeyCode::KeyG);
        assert!(layers(&app).grid);
        assert!(!layers(&app).paths);

        frame_with_new_press(&mut app, KeyCode::KeyP);
        release(&mut app, KeyCode::KeyP);
        assert!(layers(&app).grid);
        assert!(layers(&app).paths);

        frame_with_new_press(&mut app, KeyCode::KeyG);
        release(&mut app, KeyCode::KeyG);
        assert!(!layers(&app).grid);
        assert!(layers(&app).paths);
    }

    #[test]
    fn combat_layers_have_a_key_each() {
        let mut app = test_app();
        let off = DebugDraw::default();
        for (key, only_this) in [
            (
                KeyCode::KeyL,
                DebugDraw {
                    targets: true,
                    ..off
                },
            ),
            (
                KeyCode::KeyC,
                DebugDraw {
                    circles: true,
                    ..off
                },
            ),
            (
                KeyCode::KeyU,
                DebugDraw {
                    labels: true,
                    ..off
                },
            ),
            (KeyCode::KeyB, DebugDraw { armor: true, ..off }),
            (KeyCode::KeyK, DebugDraw { cover: true, ..off }),
        ] {
            frame_with_new_press(&mut app, key);
            release(&mut app, key);
            assert_eq!(layers(&app), only_this);
            frame_with_new_press(&mut app, key);
            release(&mut app, key);
            assert_eq!(layers(&app), off);
        }
    }

    #[test]
    fn holding_a_key_does_not_toggle_again() {
        let mut app = test_app();
        frame_with_new_press(&mut app, KeyCode::KeyG);
        assert!(layers(&app).grid);

        // Клавиша зажата ещё три кадра: слой остаётся включён.
        for _ in 0..3 {
            app.update();
            assert!(layers(&app).grid);
        }
    }
}
