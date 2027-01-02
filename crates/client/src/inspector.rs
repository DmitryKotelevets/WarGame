//! Инспектор выделенного юнита: отладочное окно с его данными из мира
//! симуляции.
//!
//! Окно нарисовано библиотекой egui через крейт `bevy_egui` (решение
//! № 33 в docs/decisions.md). Интерфейс egui описывается заново каждый
//! кадр обычным кодом: «окно, в нём такие строки». Хранить и обновлять
//! виджеты не нужно, поэтому для отладочных панелей он удобнее
//! интерфейса Bevy.
//!
//! Что показать, решает обычная функция `inspector_lines`: её можно
//! проверить тестом. Система `show` только выводит готовые строки.
//!
//! При нескольких выделенных показано их число и данные первого юнита
//! списка: блок на каждого при рамке на сотню юнитов не поместился бы
//! на экран.
//!
//! Здесь же ресурс `PointerOverUi`: «курсор над отладочным окном».
//! Выделение и приказы смотрят на него и не реагируют на нажатия по окну.
//! Остальной клиент про egui не знает.
//!
//! Тексты на английском (решение № 22).

use bevy::prelude::*;
use bevy_egui::input::EguiWantsInput;
use bevy_egui::{EguiContexts, egui};
use sim::modules::Modules;
use sim::squad::soldiers_alive;
use sim::stance::Stance;
use sim::unit::{Unit, UnitId, UnitState};
use sim::vec2::Vec2Fixed;
use sim::world::World as SimulationWorld;
use sim::world_dump::{module_text, side_text};

use crate::selection::Selection;
use crate::simulation::SimWorld;
use crate::unit_view::fixed_to_f32;

/// Курсор над отладочным окном egui (или тащит его). Обновляется раз
/// в кадр системой `track_pointer_over_ui`.
///
/// Отдельный ресурс, а не чтение `EguiWantsInput` прямо в системах мыши:
/// так про egui знает только этот модуль, а в тестах значение можно
/// выставить вручную.
#[derive(Resource, Default)]
pub struct PointerOverUi {
    pub over: bool,
}

/// Число метров с двумя знаками после запятой.
fn metres(value: f32) -> String {
    let text = format!("{value:.2}");
    // Число чуть меньше нуля после округления печатается как `-0.00`.
    if text == "-0.00" {
        return "0.00".to_string();
    }
    text
}

/// Точка симуляции как `x, y` в метрах. Так же точку печатает консоль.
pub fn point_text(point: Vec2Fixed) -> String {
    let x = metres(fixed_to_f32(point.x));
    let y = metres(fixed_to_f32(point.y));
    format!("{x}, {y}")
}

/// Что юнит делает, словами. Те же слова в подписи над юнитом
/// (`combat_debug.rs`).
pub fn state_text(unit: &Unit) -> String {
    match unit.state {
        UnitState::Standing { .. } => "standing".to_string(),
        // Приказ уже есть, а путь ещё ищет очередь.
        UnitState::Moving if unit.path.is_empty() => "waiting for a path".to_string(),
        UnitState::Moving => match unit.passing_target {
            Some(target) => format!("moving, firing at unit {}", target.index),
            None => "moving".to_string(),
        },
        UnitState::Returning { .. } => "returning to its post".to_string(),
        UnitState::TakingCover { .. } => "taking cover".to_string(),
        UnitState::AttackMoving => "attack-moving".to_string(),
        UnitState::Attacking { target, .. } => format!("attacking unit {}", target.index),
    }
}

/// Режим юнита словами.
pub fn stance_words(stance: Stance) -> &'static str {
    match stance {
        Stance::Defensive => "defensive",
        Stance::HoldPosition => "hold position",
        Stance::HoldFire => "hold fire",
        Stance::Aggressive => "aggressive",
    }
}

/// Строки окна инспектора. Пустой список: показывать нечего, окна нет.
///
/// Юнит из выделения, которого нет в мире, это паника: погибших
/// из выделения убирает `selection::forget_dead` сразу после шага мира.
pub fn inspector_lines(selected: &[UnitId], world: &SimulationWorld) -> Vec<String> {
    // `first` даёт первый элемент среза или `None`, если срез пуст.
    let first = match selected.first() {
        Some(first) => *first,
        None => return Vec::new(),
    };
    let unit = match world.units.get(first) {
        Some(unit) => unit,
        None => panic!("inspector_lines: selected unit {first:?} is not in the world"),
    };

    let target_line = match unit.destination() {
        Some(target) => format!("Target: {}", point_text(target)),
        None => "Target: none".to_string(),
    };

    let stats = world.game_data.unit_stats(unit.kind);
    let mut lines = vec![
        format!("Selected: {}", selected.len()),
        format!(
            "Unit: index {}, generation {}",
            unit.id.index, unit.id.generation
        ),
        format!("Position: {}", point_text(unit.position)),
        target_line,
        format!("State: {}", state_text(unit)),
        format!("Side: {}", side_text(unit.side)),
        format!("Health: {} / {}", unit.health, stats.max_health),
    ];
    // Строка есть только у отряда: у машины бойцов нет.
    if let (Some(alive), Some(squad)) = (soldiers_alive(stats, unit.health), stats.squad) {
        lines.push(format!("Soldiers: {alive} / {squad}"));
    }
    lines.push(format!("Stance: {}", stance_words(unit.stance)));
    // Строка есть, только когда есть к кому стоять лбом.
    if let Some(threat) = unit.threat {
        lines.push(format!("Facing threat: unit {}", threat.index));
    }
    // Строка есть, только когда игрок задал курс.
    if let Some(facing) = unit.facing {
        lines.push(format!("Ordered facing: {}", point_text(facing)));
    }
    // Строка есть, только когда что-то выбито.
    if let Some(line) = modules_line(&unit.modules) {
        lines.push(line);
    }
    lines
}

/// Выбитые модули и сколько секунд до конца ремонта. `None`: все целы.
fn modules_line(modules: &Modules) -> Option<String> {
    let mut parts = Vec::new();
    for (module, ticks) in modules.broken() {
        // Вверх: ноль секунд у ещё выбитого сбивал бы с толку.
        let seconds = ticks.div_ceil(sim::TICKS_PER_SECOND);
        parts.push(format!("{} {seconds} s", module_text(module)));
    }
    if parts.is_empty() {
        None
    } else {
        Some(format!("Modules: {}", parts.join(", ")))
    }
}

/// Запоминает, занят ли курсор отладочным окном. Работает каждый кадр
/// перед системами мыши.
///
/// Значение отстаёт на кадр: egui узнаёт, что курсор над окном, когда
/// рисует это окно, то есть после систем `Update`.
pub fn track_pointer_over_ui(
    egui_input: Res<EguiWantsInput>,
    mut pointer_over_ui: ResMut<PointerOverUi>,
) {
    pointer_over_ui.over = egui_input.wants_pointer_input();
}

/// Рисует окно инспектора. Работает в расписании `EguiPrimaryContextPass`:
/// в нём `bevy_egui` принимает описание интерфейса главного окна.
///
/// Возвращает `Result`: контекста egui может не быть в первых кадрах
/// или после закрытия окна, и `?` передаёт эту ошибку Bevy.
pub fn show(
    mut contexts: EguiContexts,
    selection: Res<Selection>,
    sim_world: Res<SimWorld>,
) -> Result {
    let lines = inspector_lines(&selection.units, &sim_world.world);
    if lines.is_empty() {
        return Ok(());
    }

    let context = contexts.ctx_mut()?;
    egui::Window::new("Unit")
        // Размер окна задаёт текст; тянуть за угол незачем.
        .resizable(false)
        .show(context, |ui| {
            for line in &lines {
                ui.label(line.as_str());
            }
        });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::command::Command;
    use sim::fixed::Fixed as SimFixed;
    use sim::map::Map;
    use sim::tick::Tick;

    /// Мир с тремя юнитами. Второй стоит в точке с дробными
    /// и отрицательными координатами.
    fn world_with_three_units() -> (sim::world::World, Vec<UnitId>) {
        let mut world = sim::world::World::new(1, Map::new(8, 8));
        let ids = vec![
            world.units.spawn(Vec2Fixed::from_ints(3, 4)),
            world.units.spawn(Vec2Fixed::new(
                SimFixed::from_ratio(-17, 4),
                SimFixed::from_ratio(25, 2),
            )),
            world.units.spawn(Vec2Fixed::from_ints(0, -7)),
        ];
        (world, ids)
    }

    #[test]
    fn nothing_selected_gives_no_lines() {
        let (world, _) = world_with_three_units();
        assert_eq!(inspector_lines(&[], &world), Vec::<String>::new());
    }

    #[test]
    fn standing_unit_shows_its_id_and_position() {
        let (world, ids) = world_with_three_units();
        assert_eq!(
            inspector_lines(&[ids[0]], &world),
            vec![
                "Selected: 1",
                "Unit: index 0, generation 0",
                "Position: 3.00, 4.00",
                "Target: none",
                "State: standing",
                "Side: first",
                "Health: 40 / 40",
                "Soldiers: 1 / 1",
                "Stance: defensive",
            ]
        );
    }

    #[test]
    fn wounded_enemy_shows_its_side_and_health() {
        let mut world = sim::world::World::new(1, Map::new(8, 8));
        let id = world.create_unit(
            Vec2Fixed::from_ints(3, 4),
            sim::unit::UnitKind::Vehicle,
            crate::player::ENEMY_SIDE,
        );
        world.units.get_mut(id).expect("юнит создан").health = 120;
        let lines = inspector_lines(&[id], &world);
        assert_eq!(lines[5], "Side: second");
        assert_eq!(lines[6], "Health: 120 / 300");
        // Машина не отряд: строки о бойцах нет.
        assert_eq!(lines[7], "Stance: defensive");
    }

    #[test]
    fn wounded_squad_shows_how_many_soldiers_are_left() {
        let (mut world, ids) = world_with_three_units();
        world.game_data.infantry.squad = Some(5);
        world.units.get_mut(ids[0]).expect("юнит создан").health = 32;
        let lines = inspector_lines(&[ids[0]], &world);
        assert_eq!(lines[6], "Health: 32 / 40");
        assert_eq!(lines[7], "Soldiers: 4 / 5");
    }

    #[test]
    fn negative_and_fractional_coordinates_are_printed_with_two_digits() {
        let (world, ids) = world_with_three_units();
        let lines = inspector_lines(&[ids[1]], &world);
        assert_eq!(lines[1], "Unit: index 1, generation 0");
        assert_eq!(lines[2], "Position: -4.25, 12.50");
    }

    #[test]
    fn zero_is_never_printed_with_a_minus() {
        assert_eq!(metres(0.0), "0.00");
        assert_eq!(metres(-0.0), "0.00");
        assert_eq!(metres(-0.001), "0.00");
        assert_eq!(metres(-0.01), "-0.01");
    }

    #[test]
    fn ordered_unit_shows_its_target_and_moves() {
        let (mut world, ids) = world_with_three_units();
        world.schedule_command(
            Tick::ZERO,
            Command::MoveTo {
                unit: ids[0],
                target: Vec2Fixed::from_ints(15, 10),
            },
        );
        world.step();

        let lines = inspector_lines(&[ids[0]], &world);
        assert_eq!(lines[3], "Target: 15.00, 10.00");
        assert_eq!(lines[4], "State: moving");
        // За шаг юнит сдвинулся с места.
        assert_ne!(lines[2], "Position: 3.00, 4.00");
    }

    #[test]
    fn broken_modules_are_named_with_the_seconds_left() {
        let mut modules = Modules::INTACT;
        assert_eq!(modules_line(&modules), None);
        modules.tracks = 540;
        modules.gun = 1;
        assert_eq!(
            modules_line(&modules),
            Some("Modules: tracks 18 s, gun 1 s".to_string())
        );
    }

    #[test]
    fn every_stance_has_its_own_words() {
        let (mut world, ids) = world_with_three_units();
        for (stance, line) in [
            (Stance::Defensive, "Stance: defensive"),
            (Stance::HoldPosition, "Stance: hold position"),
            (Stance::HoldFire, "Stance: hold fire"),
            (Stance::Aggressive, "Stance: aggressive"),
        ] {
            world.units.get_mut(ids[0]).expect("юнит есть").stance = stance;
            assert_eq!(inspector_lines(&[ids[0]], &world)[8], line);
        }
    }

    #[test]
    fn every_state_has_its_own_words() {
        let (mut world, ids) = world_with_three_units();
        let post = Vec2Fixed::from_ints(3, 4);
        let attacking = UnitState::Attacking {
            target: ids[2],
            reason: sim::unit::AttackReason::Ordered,
        };
        for (state, line) in [
            (UnitState::Standing { post }, "State: standing"),
            (UnitState::Moving, "State: waiting for a path"),
            (
                UnitState::Returning { post },
                "State: returning to its post",
            ),
            (UnitState::TakingCover { post }, "State: taking cover"),
            (UnitState::AttackMoving, "State: attack-moving"),
            (attacking, "State: attacking unit 2"),
        ] {
            world.units.get_mut(ids[0]).expect("юнит есть").state = state;
            assert_eq!(inspector_lines(&[ids[0]], &world)[4], line);
        }
    }

    #[test]
    fn moving_unit_shows_whom_it_fires_at() {
        let (mut world, ids) = world_with_three_units();
        let unit = world.units.get_mut(ids[0]).expect("юнит есть");
        unit.drive_along(vec![Vec2Fixed::from_ints(3, 4)]);
        assert_eq!(state_text(unit), "moving");
        unit.passing_target = Some(ids[2]);
        assert_eq!(state_text(unit), "moving, firing at unit 2");
    }

    #[test]
    fn ordered_facing_is_shown_only_when_it_is_set() {
        let (mut world, ids) = world_with_three_units();
        let is_shown = |world: &SimulationWorld| {
            inspector_lines(&[ids[0]], world).contains(&"Ordered facing: 0.00, -1.00".to_string())
        };
        assert!(!is_shown(&world));
        let unit = world.units.get_mut(ids[0]).expect("юнит есть");
        unit.facing = Some(Vec2Fixed::from_ints(0, -1));
        assert!(is_shown(&world));
    }

    #[test]
    fn several_selected_show_the_count_and_the_first_unit() {
        let (world, ids) = world_with_three_units();
        let lines = inspector_lines(&[ids[2], ids[0], ids[1]], &world);
        assert_eq!(lines[0], "Selected: 3");
        assert_eq!(lines[1], "Unit: index 2, generation 0");
        assert_eq!(lines[2], "Position: 0.00, -7.00");
    }

    #[test]
    #[should_panic(expected = "is not in the world")]
    fn selected_unit_missing_from_the_world_is_a_panic() {
        let (world, _) = world_with_three_units();
        let stranger = UnitId {
            index: 99,
            generation: 0,
        };
        inspector_lines(&[stranger], &world);
    }

    #[test]
    fn pointer_over_ui_copies_what_egui_says() {
        // `EguiWantsInput` по умолчанию: курсор не над окном. Выставить
        // в нём «над окном» тест не может: поля закрыты.
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<EguiWantsInput>()
            .insert_resource(PointerOverUi { over: true })
            .add_systems(Update, track_pointer_over_ui);
        app.update();
        assert!(!app.world().resource::<PointerOverUi>().over);
    }
}
