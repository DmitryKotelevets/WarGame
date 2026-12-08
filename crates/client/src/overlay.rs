//! Оверлей в углу экрана: FPS, номер тика и скорость симуляции.
//!
//! Нужен, чтобы на глаз видеть две разные частоты: кадры рисуются так
//! часто, как успевает экран, а тики идут ровно `sim::TICKS_PER_SECOND`
//! раз в секунду на обычной скорости. Тик берётся из мира симуляции,
//! пауза и скорость из времени Bevy (см. `simulation.rs`).
//!
//! Тексты на английском (решение № 22 в docs/decisions.md).

use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;
use bevy::text::FontSize;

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
pub fn overlay_text(fps: Option<f64>, tick: u32, paused: bool, speed: f32) -> String {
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
    format!("{fps_line}\nTick: {tick}\n{speed_line}")
}

/// Создаёт текст в левом верхнем углу. Выполняется один раз при запуске.
pub fn setup(mut commands: Commands) {
    commands.spawn((
        OverlayText,
        Text::new(overlay_text(None, 0, false, 1.0)),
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

/// Каждый кадр записывает в текст свежие FPS, номер тика и скорость.
///
/// `Single` означает «ровно один объект с такими компонентами». Если их
/// окажется ноль или два, Bevy сообщит об ошибке, а не промолчит.
pub fn update_text(
    diagnostics: Res<DiagnosticsStore>,
    sim_world: Res<SimWorld>,
    virtual_time: Res<Time<Virtual>>,
    mut text: Single<&mut Text, With<OverlayText>>,
) {
    // Сглаженное значение: среднее за последние кадры с большим весом
    // у недавних. Мгновенное значение мелькало бы и не читалось.
    let fps = match diagnostics.get(&FrameTimeDiagnosticsPlugin::FPS) {
        Some(diagnostic) => diagnostic.smoothed(),
        None => None,
    };

    let new_text = overlay_text(
        fps,
        sim_world.world.tick.raw(),
        virtual_time.is_paused(),
        virtual_time.relative_speed(),
    );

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
            overlay_text(Some(59.6), 123, false, 1.0),
            "FPS: 60\nTick: 123\nSpeed: 1x"
        );
    }

    #[test]
    fn shows_dashes_until_fps_is_measured() {
        assert_eq!(
            overlay_text(None, 0, false, 1.0),
            "FPS: --\nTick: 0\nSpeed: 1x"
        );
    }

    #[test]
    fn shows_the_speed_multiplier() {
        assert_eq!(
            overlay_text(Some(60.0), 7, false, 4.0),
            "FPS: 60\nTick: 7\nSpeed: 4x"
        );
    }

    #[test]
    fn shows_paused_instead_of_speed() {
        // Скорость 4 сохранена, но на паузе не показывается.
        assert_eq!(
            overlay_text(Some(60.0), 7, true, 4.0),
            "FPS: 60\nTick: 7\nPaused"
        );
    }
}
