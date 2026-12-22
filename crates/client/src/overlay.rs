//! Оверлей в углу экрана: FPS, номер тика, скорость симуляции и точка
//! на земле под курсором.
//!
//! Нужен, чтобы на глаз видеть две разные частоты: кадры рисуются так
//! часто, как успевает экран, а тики идут ровно `sim::TICKS_PER_SECOND`
//! раз в секунду на обычной скорости. Тик берётся из мира симуляции,
//! пауза и скорость из времени Bevy (см. `simulation.rs`). Точка под
//! курсором показана в осях симуляции: по ней видно, куда уйдёт приказ.
//!
//! При прогоне сценария ниже идут его строки: файл, тик из общего числа,
//! а на паузе хеш мира (`scenario_run.rs`). В обычной игре последней
//! стоит строка о перезагрузке файла параметров, если она была
//! (`data_file.rs`).
//!
//! Тексты на английском (решение № 22 в docs/decisions.md).

use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;
use bevy::text::FontSize;

use crate::cursor::{CursorGround, sim_xy};
use crate::data_file::{DataFile, status_line};
use crate::scenario_run::{ScenarioRun, scenario_lines};
use crate::simulation::SimWorld;

/// Отступ текста от левого и верхнего края окна в логических пикселях.
const MARGIN_PX: f32 = 8.0;

/// Размер шрифта в логических пикселях: читается, но не закрывает сцену.
const FONT_SIZE_PX: f32 = 18.0;

/// Метка на тексте оверлея. Данных в ней нет: она нужна, чтобы система
/// обновления находила именно этот текст среди всех текстов интерфейса.
#[derive(Component)]
pub struct OverlayText;

/// Собирает текст оверлея. Обычная функция без Bevy, чтобы её можно было
/// проверить тестом без окна.
///
/// `fps` равен `None`, пока Bevy не накопил измерений (первые кадры).
/// Тогда вместо числа стоят прочерки: ноль выглядел бы как настоящий замер.
///
/// На паузе третья строка это `Paused` вместо скорости: скорость
/// сохраняется, но пока время стоит, она ни на что не влияет.
///
/// `cursor` это точка на земле под курсором в осях симуляции; `None`,
/// если курсор не над землёй.
pub fn overlay_text(
    fps: Option<f64>,
    tick: u32,
    paused: bool,
    speed: f32,
    cursor: Option<Vec2>,
) -> String {
    let fps_line = match fps {
        // `{fps:.0}` печатает число без дробной части с округлением.
        Some(fps) => format!("FPS: {fps:.0}"),
        None => "FPS: --".to_string(),
    };
    let speed_line = if paused {
        "Paused".to_string()
    } else {
        // Скорости это 1, 2, 4, 8: `f32` без дробной части печатается
        // как целое.
        format!("Speed: {speed}x")
    };
    let cursor_line = match cursor {
        // `{:.1}` печатает один знак после запятой: дециметры.
        Some(cursor) => format!("Cursor: {:.1}, {:.1}", cursor.x, cursor.y),
        None => "Cursor: --".to_string(),
    };
    format!("{fps_line}\nTick: {tick}\n{speed_line}\n{cursor_line}")
}

/// Создаёт текст в левом верхнем углу. Выполняется один раз при запуске.
pub fn setup(mut commands: Commands) {
    commands.spawn((
        OverlayText,
        Text::new(overlay_text(None, 0, false, 1.0, None)),
        // Шрифт не указан: берётся встроенный в Bevy (урезанный FiraMono,
        // только латиница). Он моноширинный, поэтому цифры не «прыгают».
        TextFont {
            font_size: FontSize::Px(FONT_SIZE_PX),
            ..default()
        },
        TextColor(Color::WHITE),
        // Absolute: положение задаётся отступами от краёв окна, поэтому
        // текст остаётся в углу при любом размере окна.
        Node {
            position_type: PositionType::Absolute,
            left: px(MARGIN_PX),
            top: px(MARGIN_PX),
            ..default()
        },
    ));
}

/// Каждый кадр записывает в текст свежие FPS, номер тика, скорость
/// и точку под курсором.
///
/// `Single` означает «ровно один объект с такими компонентами». Если их
/// окажется ноль или два, Bevy сообщит об ошибке, а не промолчит.
pub fn update_text(
    diagnostics: Res<DiagnosticsStore>,
    sim_world: Res<SimWorld>,
    virtual_time: Res<Time<Virtual>>,
    cursor_ground: Res<CursorGround>,
    run: Option<Res<ScenarioRun>>,
    data_file: Option<Res<DataFile>>,
    mut text: Single<&mut Text, With<OverlayText>>,
) {
    // Сглаженное значение: среднее за последние кадры с большим весом
    // у недавних. Мгновенное значение мелькало бы и не читалось.
    let fps = match diagnostics.get(&FrameTimeDiagnosticsPlugin::FPS) {
        Some(diagnostic) => diagnostic.smoothed(),
        None => None,
    };

    // `map` применяет функцию к значению внутри `Some`, а `None`
    // оставляет как есть.
    let cursor = cursor_ground.point.map(sim_xy);

    let mut new_text = overlay_text(
        fps,
        sim_world.world.tick.raw(),
        virtual_time.is_paused(),
        virtual_time.relative_speed(),
        cursor,
    );

    // Прогон сценария: его строки идут ниже обычных.
    if let Some(run) = run {
        // Хеш только на паузе: он проходит по всей карте и всем
        // юнитам, считать его каждый кадр на ходу незачем, а прочитать
        // число всё равно можно, только когда мир стоит.
        let hash = if virtual_time.is_paused() {
            Some(sim_world.world.hash())
        } else {
            None
        };
        new_text.push('\n');
        new_text.push_str(&scenario_lines(&run, sim_world.world.tick.raw(), hash));
    }

    // Файл параметров меняли во время игры: чем это кончилось. Два условия
    // в одном `if`: файл есть и сказать о нём есть что.
    if let Some(data_file) = data_file
        && let Some(line) = status_line(&data_file.status)
    {
        new_text.push('\n');
        new_text.push_str(&line);
    }

    // Пишем только при изменении: любая запись в `Text` заставляет Bevy
    // заново раскладывать буквы, а тик меняется реже, чем кадр.
    if text.0 != new_text {
        text.0 = new_text;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_rounded_fps_and_tick() {
        assert_eq!(
            overlay_text(Some(59.6), 123, false, 1.0, None),
            "FPS: 60\nTick: 123\nSpeed: 1x\nCursor: --"
        );
    }

    #[test]
    fn shows_dashes_until_fps_is_measured() {
        assert_eq!(
            overlay_text(None, 0, false, 1.0, None),
            "FPS: --\nTick: 0\nSpeed: 1x\nCursor: --"
        );
    }

    #[test]
    fn shows_the_speed_multiplier() {
        assert_eq!(
            overlay_text(Some(60.0), 7, false, 4.0, None),
            "FPS: 60\nTick: 7\nSpeed: 4x\nCursor: --"
        );
    }

    #[test]
    fn shows_paused_instead_of_speed() {
        // Скорость 4 сохранена, но на паузе не показывается.
        assert_eq!(
            overlay_text(Some(60.0), 7, true, 4.0, None),
            "FPS: 60\nTick: 7\nPaused\nCursor: --"
        );
    }

    #[test]
    fn shows_the_ground_point_under_the_cursor() {
        let cursor = Some(Vec2::new(12.34, -4.5));
        assert_eq!(
            overlay_text(Some(60.0), 7, false, 1.0, cursor),
            "FPS: 60\nTick: 7\nSpeed: 1x\nCursor: 12.3, -4.5"
        );
    }
}
