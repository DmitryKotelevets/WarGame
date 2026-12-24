//! Выделение мышью: клик и рамка.
//!
//! Левая кнопка нажата: запоминается место курсора. Кнопка отпущена:
//! если курсор за это время сдвинулся больше чем на несколько пикселей,
//! это рамка, и выделяются все юниты внутри неё. Если не сдвинулся, это
//! клик, и выделяется юнит под курсором. В обоих случаях новое выделение
//! заменяет старое; пустая рамка и клик мимо его снимают.
//!
//! Рамка берёт только своих: ею собирают отряд для приказа. Клик выделяет
//! и чужого, чтобы посмотреть его в инспекторе; приказать ему нельзя
//! (`orders.rs`).
//!
//! Рамка живёт на экране, а не в мире. Она сравнивает прямоугольник
//! в пикселях окна с экранными точками центров кубов: куб в рамке, если
//! внутри неё его центр. Клик ищет куб лучом (`selection::unit_under_ray`).
//!
//! Система смотрит на «кнопка не зажата», а не на событие отпускания:
//! если кнопку отпустили за пределами окна и событие потерялось, рамка
//! всё равно завершится и не залипнет.
//!
//! Прямоугольник на экране это узел интерфейса Bevy. Он создаётся один
//! раз скрытым, а потом только меняет место, размер и видимость.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use sim::unit::UnitId;

use crate::camera::CameraRig;
use crate::cursor::CursorGround;
use crate::inspector::PointerOverUi;
use crate::selection::{Selection, unit_under_ray};
use crate::unit_shapes::EnemyShape;
use crate::unit_view::UnitView;

/// Сдвиг курсора в логических пикселях, после которого нажатие считается
/// рамкой. Меньше это клик: рука при нажатии всегда немного дрожит.
const DRAG_THRESHOLD_PX: f32 = 4.0;

/// Толщина линии рамки в логических пикселях.
const BOX_BORDER_PX: f32 = 1.0;

/// Цвет линии рамки: тот же зелёный, что у колец выделения.
const BOX_BORDER_COLOR: Color = Color::srgb(0.2, 1.0, 0.3);

/// Заливка рамки: тот же цвет, почти прозрачный, чтобы сцену было видно.
const BOX_FILL_COLOR: Color = Color::srgba(0.2, 1.0, 0.3, 0.15);

/// Состояние левой кнопки мыши для выделения. Точки в логических
/// пикселях окна от левого верхнего угла.
#[derive(Resource, Default)]
pub struct SelectionDrag {
    /// Где кнопку нажали. `None`: кнопка не зажата.
    pub start: Option<Vec2>,
    /// Где курсор сейчас. Если курсор ушёл за край окна, здесь остаётся
    /// последнее известное место. Имеет смысл, только пока `start` задан.
    pub current: Vec2,
}

/// Метка на узле интерфейса, которым нарисована рамка.
#[derive(Component)]
pub struct SelectionBox;

/// Рамка это или клик: сдвинулся ли курсор дальше порога.
pub fn is_box(start: Vec2, current: Vec2) -> bool {
    start.distance(current) > DRAG_THRESHOLD_PX
}

/// Прямоугольник рамки, если она сейчас тянется. `None`: кнопка
/// не зажата или сдвиг пока меньше порога.
pub fn drag_rect(drag: &SelectionDrag) -> Option<Rect> {
    // `?` у `Option`: если кнопка не зажата (`None`), функция сразу
    // возвращает `None`.
    let start = drag.start?;
    if !is_box(start, drag.current) {
        return None;
    }
    // `from_corners` сам разбирается, какой угол левый верхний: тянуть
    // рамку можно в любую сторону.
    Some(Rect::from_corners(start, drag.current))
}

/// Юниты, чьи экранные точки лежат внутри прямоугольника. `cubes` это
/// пары «юнит и точка центра его куба на экране».
///
/// Результат идёт по возрастанию номера ячейки юнита, а не в порядке
/// входа: по этому списку в шаге 3.6 пойдут команды, и их порядок
/// не должен зависеть от того, как Bevy обошёл кубы.
pub fn units_in_rect(rect: Rect, cubes: &[(UnitId, Vec2)]) -> Vec<UnitId> {
    let mut units: Vec<UnitId> = Vec::new();
    for &(id, point) in cubes {
        if rect.contains(point) {
            units.push(id);
        }
    }
    units.sort_by_key(|id| id.index);
    units
}

/// Где точка мира видна в окне (логические пиксели). `None`, если точка
/// за спиной камеры или камера ещё не готова (первые кадры).
pub fn screen_point(camera: &Camera, camera_transform: &Transform, point: Vec3) -> Option<Vec2> {
    // По `Transform`, а не по `GlobalTransform`: см. `cursor.rs`.
    let global_transform = GlobalTransform::from(*camera_transform);
    camera.world_to_viewport(&global_transform, point).ok()
}

/// Следит за левой кнопкой мыши и меняет выделение, когда её отпустили.
/// Работает каждый кадр после `cursor::track`.
// У системы восемь параметров, а clippy считает подозрительными функции
// длиннее семи. Параметры системы Bevy это список того, что она читает
// и пишет, а не аргументы, которые кто-то передаёт руками, поэтому
// проверка здесь выключена. Если список вырастет ещё, систему стоит
// разделить на «следить за кнопкой» и «менять выделение».
#[allow(clippy::too_many_arguments)]
pub fn select_with_mouse(
    buttons: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &Transform), With<CameraRig>>,
    cursor_ground: Res<CursorGround>,
    pointer_over_ui: Res<PointerOverUi>,
    // `Has` отвечает «есть ли у сущности такая метка», не требуя её.
    views: Query<(&UnitView, &Transform, Has<EnemyShape>)>,
    mut drag: ResMut<SelectionDrag>,
    mut selection: ResMut<Selection>,
) {
    let cursor = match windows.single() {
        Ok(window) => window.cursor_position(),
        // Главного окна нет: его уже закрыли, идёт последний кадр.
        Err(_) => None,
    };

    // Нажатие: начало возможной рамки. Нажать можно только там, где
    // есть курсор.
    if buttons.just_pressed(MouseButton::Left) {
        if pointer_over_ui.over {
            // Нажали на отладочное окно, а не на сцену. Проверяется
            // только нажатие: рамка, начатая на сцене и отпущенная над
            // окном, завершится как обычно.
            return;
        }
        if let Some(cursor) = cursor {
            drag.start = Some(cursor);
            drag.current = cursor;
        }
        return;
    }

    let start = match drag.start {
        Some(start) => start,
        // Кнопка не зажата, делать нечего.
        None => return,
    };

    // Курсор вне окна: `current` остаётся на последнем известном месте.
    if let Some(cursor) = cursor {
        drag.current = cursor;
    }

    if buttons.pressed(MouseButton::Left) {
        // Рамка ещё тянется. Выделение меняется только при отпускании.
        return;
    }

    // Кнопку отпустили.
    drag.start = None;

    if is_box(start, drag.current) {
        let rect = Rect::from_corners(start, drag.current);
        let (camera, camera_transform) = cameras
            .single()
            .expect("select_with_mouse: there must be exactly one camera");

        let mut cubes: Vec<(UnitId, Vec2)> = Vec::new();
        for (view, transform, is_enemy) in &views {
            if is_enemy {
                continue;
            }
            // Куб за спиной камеры на экране не виден и в рамку не попадает.
            if let Some(point) = screen_point(camera, camera_transform, transform.translation) {
                cubes.push((view.id, point));
            }
        }
        selection.units = units_in_rect(rect, &cubes);
    } else {
        let ray = match cursor_ground.ray {
            Some(ray) => ray,
            // Луча нет: курсор ушёл из окна или камера ещё не готова.
            // Клика по сцене не было, выделение не трогаем.
            None => return,
        };

        let mut cubes: Vec<(UnitId, Vec3)> = Vec::new();
        for (view, transform, _) in &views {
            cubes.push((view.id, transform.translation));
        }

        selection.units.clear();
        // Клик мимо кубов оставляет список пустым: выделение снято.
        if let Some(id) = unit_under_ray(ray, &cubes) {
            selection.units.push(id);
        }
    }
}

/// Создаёт узел рамки, скрытый. Выполняется один раз при запуске.
pub fn setup_box(mut commands: Commands) {
    commands.spawn((
        SelectionBox,
        // Absolute: место задаётся отступами от краёв окна. Отступы
        // и размер каждый кадр ставит `show_box`.
        Node {
            position_type: PositionType::Absolute,
            border: UiRect::all(px(BOX_BORDER_PX)),
            ..default()
        },
        BorderColor::all(BOX_BORDER_COLOR),
        BackgroundColor(BOX_FILL_COLOR),
        Visibility::Hidden,
    ));
}

/// Ставит рамку на экране по состоянию мыши или прячет её. Работает
/// каждый кадр после `select_with_mouse`.
pub fn show_box(
    drag: Res<SelectionDrag>,
    mut boxes: Query<(&mut Node, &mut Visibility), With<SelectionBox>>,
) {
    let (mut node, mut visibility) = boxes
        .single_mut()
        .expect("show_box: there must be exactly one selection box");

    match drag_rect(&drag) {
        Some(rect) => {
            node.left = px(rect.min.x);
            node.top = px(rect.min.y);
            node.width = px(rect.width());
            node.height = px(rect.height());
            *visibility = Visibility::Visible;
        }
        None => {
            // Запись в компонент заставляет Bevy пересчитывать интерфейс,
            // поэтому скрытую рамку каждый кадр заново не прячем.
            if *visibility != Visibility::Hidden {
                *visibility = Visibility::Hidden;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{camera_transform, start_rig};
    use crate::cursor::tests::{WINDOW, camera_for_an_800_by_600_window};
    use crate::cursor::track;
    use crate::unit_view::CUBE_SIZE;

    fn unit(index: u32) -> UnitId {
        UnitId {
            index,
            generation: 0,
        }
    }

    #[test]
    fn small_shift_is_a_click_and_a_larger_one_is_a_box() {
        let start = Vec2::new(100.0, 100.0);
        assert!(!is_box(start, start));
        assert!(!is_box(start, Vec2::new(103.0, 100.0)));
        assert!(is_box(start, Vec2::new(105.0, 100.0)));
        assert!(is_box(start, Vec2::new(100.0, 95.0)));
        // По диагонали вверх-влево: 4 и 4 пикселя это 5,7 по прямой.
        assert!(is_box(start, Vec2::new(96.0, 96.0)));
    }

    #[test]
    fn rect_takes_the_points_inside_it() {
        let cubes = [
            (unit(1), Vec2::new(50.0, 50.0)),
            (unit(2), Vec2::new(150.0, 50.0)),
            (unit(3), Vec2::new(50.0, 150.0)),
        ];
        let rect = Rect::from_corners(Vec2::new(0.0, 0.0), Vec2::new(100.0, 100.0));
        assert_eq!(units_in_rect(rect, &cubes), vec![unit(1)]);
        assert_eq!(units_in_rect(rect, &[]), vec![]);
    }

    #[test]
    fn rect_dragged_backwards_takes_the_same_points() {
        let cubes = [
            (unit(1), Vec2::new(50.0, 50.0)),
            (unit(2), Vec2::new(150.0, 50.0)),
        ];
        // Справа налево и снизу вверх.
        let rect = Rect::from_corners(Vec2::new(100.0, 100.0), Vec2::new(0.0, 0.0));
        assert_eq!(units_in_rect(rect, &cubes), vec![unit(1)]);
    }

    #[test]
    fn result_is_ordered_by_unit_index() {
        let point = Vec2::new(50.0, 50.0);
        let cubes = [(unit(5), point), (unit(2), point), (unit(9), point)];
        let rect = Rect::from_corners(Vec2::ZERO, Vec2::new(100.0, 100.0));
        assert_eq!(units_in_rect(rect, &cubes), vec![unit(2), unit(5), unit(9)]);
    }

    #[test]
    fn camera_focus_is_seen_in_the_centre_of_the_window() {
        let camera = camera_for_an_800_by_600_window();
        let transform = camera_transform(&start_rig());
        let point =
            screen_point(&camera, &transform, start_rig().focus).expect("фокус перед камерой");
        assert!(point.distance(WINDOW / 2.0) < 0.01, "{point}");
    }

    #[test]
    fn point_behind_the_camera_has_no_screen_point() {
        let camera = camera_for_an_800_by_600_window();
        let transform = camera_transform(&start_rig());
        // Камера стоит в (0, 40, 28) и смотрит на начало координат.
        // Точка дальше от начала по той же прямой лежит у неё за спиной.
        let behind = transform.translation * 2.0;
        assert_eq!(screen_point(&camera, &transform, behind), None);
    }

    /// Центры трёх кубов в тестовом мире. Первые два стоят рядом,
    /// третий далеко слева.
    const CUBES: [Vec3; 3] = [
        Vec3::new(0.0, CUBE_SIZE / 2.0, 0.0),
        Vec3::new(6.0, CUBE_SIZE / 2.0, 0.0),
        Vec3::new(-15.0, CUBE_SIZE / 2.0, 0.0),
    ];

    /// Приложение Bevy без рендера: окно 800 на 600, готовая камера,
    /// три куба (юниты 0, 1, 2), рамка и системы мыши в том же порядке,
    /// что в клиенте.
    fn test_app() -> App {
        let mut app = App::new();
        // Ровная земля: её читает `track`.
        crate::cursor::tests::insert_flat_ground(&mut app);
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<CursorGround>()
            .init_resource::<Selection>()
            .init_resource::<SelectionDrag>()
            .init_resource::<PointerOverUi>()
            .add_systems(Startup, setup_box)
            .add_systems(Update, (track, select_with_mouse, show_box).chain());

        let mut window = Window::default();
        window.resolution.set(WINDOW.x, WINDOW.y);
        app.world_mut().spawn((window, PrimaryWindow));

        let rig = start_rig();
        app.world_mut().spawn((
            camera_for_an_800_by_600_window(),
            camera_transform(&rig),
            rig,
        ));

        for (index, centre) in CUBES.into_iter().enumerate() {
            app.world_mut().spawn((
                UnitView {
                    id: unit(index as u32),
                    previous: centre,
                    current: centre,
                },
                Transform::from_translation(centre),
            ));
        }
        app
    }

    /// Где центр куба виден в тестовом окне.
    fn cube_on_screen(index: usize) -> Vec2 {
        let camera = camera_for_an_800_by_600_window();
        let transform = camera_transform(&start_rig());
        screen_point(&camera, &transform, CUBES[index]).expect("куб перед камерой")
    }

    /// Ставит курсор в точку окна; `None` уводит его из окна.
    fn move_cursor(app: &mut App, cursor: Option<Vec2>) {
        let mut windows = app.world_mut().query::<&mut Window>();
        let mut window = windows.single_mut(app.world_mut()).expect("окно одно");
        window.set_cursor_position(cursor);
    }

    /// Один кадр. Плагина ввода в тесте нет, поэтому отметки «только что
    /// нажата» и «только что отпущена» снимаем сами, как он делает
    /// в конце каждого кадра. Сама кнопка остаётся зажатой.
    fn frame(app: &mut App) {
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .clear();
    }

    fn press(app: &mut App, button: MouseButton) {
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(button);
        frame(app);
    }

    fn release(app: &mut App, button: MouseButton) {
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .release(button);
        frame(app);
    }

    fn selected(app: &App) -> Vec<UnitId> {
        app.world().resource::<Selection>().units.clone()
    }

    fn select(app: &mut App, units: Vec<UnitId>) {
        app.world_mut().resource_mut::<Selection>().units = units;
    }

    /// Что записано в узел рамки: (left, top, width, height) и виден ли он.
    fn box_node(app: &mut App) -> ([Val; 4], bool) {
        let mut boxes = app
            .world_mut()
            .query_filtered::<(&Node, &Visibility), With<SelectionBox>>();
        let (node, visibility) = boxes.single(app.world()).expect("рамка одна");
        let numbers = [node.left, node.top, node.width, node.height];
        (numbers, *visibility == Visibility::Visible)
    }

    #[test]
    fn press_and_release_in_place_on_a_cube_selects_it() {
        let mut app = test_app();
        // Прежнее выделение заменяется, а не дополняется.
        select(&mut app, vec![unit(2)]);
        move_cursor(&mut app, Some(cube_on_screen(1)));
        press(&mut app, MouseButton::Left);
        // Пока кнопка зажата, выделение прежнее.
        assert_eq!(selected(&app), vec![unit(2)]);
        release(&mut app, MouseButton::Left);
        assert_eq!(selected(&app), vec![unit(1)]);
    }

    #[test]
    fn press_and_release_in_place_on_the_ground_clears_the_selection() {
        let mut app = test_app();
        select(&mut app, vec![unit(1)]);
        // Между вторым и третьим кубом пусто.
        let empty = (cube_on_screen(0) + cube_on_screen(2)) / 2.0;
        move_cursor(&mut app, Some(empty));
        press(&mut app, MouseButton::Left);
        release(&mut app, MouseButton::Left);
        assert_eq!(selected(&app), vec![]);
    }

    #[test]
    fn dragged_box_selects_the_cubes_inside_it_and_only_them() {
        let mut app = test_app();
        select(&mut app, vec![unit(2)]);
        let margin = Vec2::new(30.0, 30.0);
        move_cursor(&mut app, Some(cube_on_screen(0) - margin));
        press(&mut app, MouseButton::Left);
        move_cursor(&mut app, Some(cube_on_screen(1) + margin));
        frame(&mut app);
        // Рамка тянется, кнопка зажата: выделение ещё прежнее.
        assert_eq!(selected(&app), vec![unit(2)]);
        release(&mut app, MouseButton::Left);
        assert_eq!(selected(&app), vec![unit(0), unit(1)]);
    }

    /// Делает куб юнита `index` чужим.
    fn make_enemy(app: &mut App, index: u32) {
        let mut views = app.world_mut().query::<(Entity, &UnitView)>();
        let mut found = None;
        for (entity, view) in views.iter(app.world()) {
            if view.id == unit(index) {
                found = Some(entity);
            }
        }
        let entity = found.expect("куб есть");
        app.world_mut().entity_mut(entity).insert(EnemyShape);
    }

    #[test]
    fn box_skips_enemies() {
        let mut app = test_app();
        make_enemy(&mut app, 0);
        let margin = Vec2::new(30.0, 30.0);
        move_cursor(&mut app, Some(cube_on_screen(0) - margin));
        press(&mut app, MouseButton::Left);
        move_cursor(&mut app, Some(cube_on_screen(1) + margin));
        release(&mut app, MouseButton::Left);
        assert_eq!(selected(&app), vec![unit(1)]);
    }

    #[test]
    fn click_selects_an_enemy() {
        let mut app = test_app();
        make_enemy(&mut app, 1);
        move_cursor(&mut app, Some(cube_on_screen(1)));
        press(&mut app, MouseButton::Left);
        release(&mut app, MouseButton::Left);
        assert_eq!(selected(&app), vec![unit(1)]);
    }

    #[test]
    fn empty_box_clears_the_selection() {
        let mut app = test_app();
        select(&mut app, vec![unit(1)]);
        // Верхний левый угол окна: кубов там нет.
        move_cursor(&mut app, Some(Vec2::new(10.0, 10.0)));
        press(&mut app, MouseButton::Left);
        move_cursor(&mut app, Some(Vec2::new(60.0, 40.0)));
        release(&mut app, MouseButton::Left);
        assert_eq!(selected(&app), vec![]);
    }

    #[test]
    fn box_ends_at_the_last_known_place_when_the_cursor_leaves_the_window() {
        let mut app = test_app();
        let margin = Vec2::new(30.0, 30.0);
        move_cursor(&mut app, Some(cube_on_screen(0) - margin));
        press(&mut app, MouseButton::Left);
        move_cursor(&mut app, Some(cube_on_screen(1) + margin));
        frame(&mut app);
        move_cursor(&mut app, None);
        frame(&mut app);
        release(&mut app, MouseButton::Left);
        assert_eq!(selected(&app), vec![unit(0), unit(1)]);
    }

    #[test]
    fn right_button_does_nothing() {
        let mut app = test_app();
        select(&mut app, vec![unit(2)]);
        move_cursor(&mut app, Some(cube_on_screen(0)));
        press(&mut app, MouseButton::Right);
        move_cursor(&mut app, Some(cube_on_screen(1)));
        release(&mut app, MouseButton::Right);
        assert_eq!(selected(&app), vec![unit(2)]);
        assert!(!box_node(&mut app).1);
    }

    #[test]
    fn box_on_the_screen_follows_the_drag_and_hides_after_it() {
        let mut app = test_app();
        frame(&mut app);
        assert!(!box_node(&mut app).1, "до нажатия рамки нет");

        move_cursor(&mut app, Some(Vec2::new(100.0, 200.0)));
        press(&mut app, MouseButton::Left);
        assert!(!box_node(&mut app).1, "нажатие без сдвига это ещё не рамка");

        move_cursor(&mut app, Some(Vec2::new(102.0, 201.0)));
        frame(&mut app);
        assert!(!box_node(&mut app).1, "сдвиг меньше порога");

        // Тянем влево и вниз: левый верхний угол рамки не там, где нажали.
        move_cursor(&mut app, Some(Vec2::new(40.0, 260.0)));
        frame(&mut app);
        let (numbers, visible) = box_node(&mut app);
        assert!(visible);
        assert_eq!(
            numbers,
            [Val::Px(40.0), Val::Px(200.0), Val::Px(60.0), Val::Px(60.0)]
        );

        release(&mut app, MouseButton::Left);
        assert!(!box_node(&mut app).1, "после отпускания рамка скрыта");
    }

    fn set_pointer_over_ui(app: &mut App, over: bool) {
        app.world_mut().resource_mut::<PointerOverUi>().over = over;
    }

    #[test]
    fn press_over_a_debug_window_starts_neither_a_click_nor_a_box() {
        let mut app = test_app();
        select(&mut app, vec![unit(2)]);
        set_pointer_over_ui(&mut app, true);

        // Клик на месте над кубом.
        move_cursor(&mut app, Some(cube_on_screen(1)));
        press(&mut app, MouseButton::Left);
        release(&mut app, MouseButton::Left);
        assert_eq!(selected(&app), vec![unit(2)]);

        // Протяжка через два куба.
        let margin = Vec2::new(30.0, 30.0);
        move_cursor(&mut app, Some(cube_on_screen(0) - margin));
        press(&mut app, MouseButton::Left);
        move_cursor(&mut app, Some(cube_on_screen(1) + margin));
        frame(&mut app);
        assert!(!box_node(&mut app).1, "рамки на экране нет");
        release(&mut app, MouseButton::Left);
        assert_eq!(selected(&app), vec![unit(2)]);
    }

    #[test]
    fn box_started_on_the_scene_ends_normally_over_a_debug_window() {
        let mut app = test_app();
        let margin = Vec2::new(30.0, 30.0);
        move_cursor(&mut app, Some(cube_on_screen(0) - margin));
        press(&mut app, MouseButton::Left);
        move_cursor(&mut app, Some(cube_on_screen(1) + margin));
        set_pointer_over_ui(&mut app, true);
        frame(&mut app);
        release(&mut app, MouseButton::Left);
        assert_eq!(selected(&app), vec![unit(0), unit(1)]);
    }
}
