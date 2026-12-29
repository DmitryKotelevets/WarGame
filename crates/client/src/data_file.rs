//! Файл параметров юнитов и оружия, `data/game.txt`: чтение при запуске
//! и горячая перезагрузка.
//!
//! Раз в полсекунды клиент перечитывает файл и сравнивает текст с прошлым.
//! Текст изменился: он разбирается (`data::parse`), и новые параметры
//! уходят в мир командой `Command::SetGameData`. Мимо команд менять мир
//! нельзя и здесь: иначе прогон с правкой нельзя было бы повторить.
//!
//! Сравнивается сам текст, а не время изменения файла: файл в пару
//! килобайт читается мгновенно, а время изменения разные редакторы
//! и системы ведут по-разному.
//!
//! Ошибка в файле игру не останавливает: мир живёт на прежних числах,
//! а оверлей показывает, что не так (`status_line`).
//!
//! При запуске со сценарием файл не читается, ресурса `DataFile` нет:
//! сценарий идёт на образцовых параметрах, иначе его хеш не сошёлся бы
//! с эталоном.

use crate::simulation::SimWorld;
use bevy::prelude::*;
use sim::command::Command;
use sim::game_data::GameData;
use std::time::Duration;

/// Файл параметров. Путь считается от текущей папки, как у карты
/// (`simulation::MAP_PATH`).
pub const DATA_PATH: &str = "data/game.txt";

/// Как часто файл перечитывается: правка видна почти сразу, а чтений
/// всего два в секунду.
const CHECK_PERIOD: Duration = Duration::from_millis(500);

/// Чем закончилась последняя перезагрузка.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DataStatus {
    /// Файл с запуска не менялся.
    Unchanged,
    /// Новые параметры поставлены в очередь на этот тик.
    Reloaded { tick: u32 },
    /// Файл не читается или в нём ошибка, мир живёт на прежних параметрах.
    Broken { message: String },
}

/// Файл, за которым следит клиент.
#[derive(Resource)]
pub struct DataFile {
    path: String,
    /// Что дало последнее чтение: текст или сообщение об ошибке.
    /// Перезагрузка нужна, только когда новое чтение дало другое.
    seen: Result<String, String>,
    timer: Timer,
    pub status: DataStatus,
    /// Последние исправные параметры из файла. С ними начинается игра
    /// после рестарта (`restart.rs`): в мире они могли ещё не действовать,
    /// если команда ждала в очереди.
    pub game_data: GameData,
}

/// Читает файл целиком. Ошибка это сообщение на английском, с именем файла.
fn read(path: &str) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) => Err(format!("cannot read '{path}': {error}")),
    }
}

/// Разбирает прочитанный текст. К ошибке разбора добавляется имя файла.
fn parse(path: &str, text: &str) -> Result<GameData, String> {
    match data::parse::parse_game_data(text) {
        Ok(game_data) => Ok(game_data),
        Err(message) => Err(format!("{path}: {message}")),
    }
}

/// Первое чтение, до создания мира. Здесь ошибка это отказ запускаться:
/// прежних параметров, на которых можно жить, ещё нет.
pub fn load(path: &str) -> Result<(DataFile, GameData), String> {
    let text = read(path)?;
    let game_data = parse(path, &text)?;
    let file = DataFile {
        path: path.to_string(),
        seen: Ok(text),
        timer: Timer::new(CHECK_PERIOD, TimerMode::Repeating),
        status: DataStatus::Unchanged,
        // `clone`: одни параметры уходят в мир, другие остаются здесь.
        game_data: game_data.clone(),
    };
    Ok((file, game_data))
}

/// Система: следит за файлом. Работает каждый кадр, читает файл раз
/// в `CHECK_PERIOD`.
///
/// Время настоящее (`Time<Real>`), а не игровое: править числа удобнее
/// всего на паузе, а игровое время на ней стоит. Команда тогда ждёт
/// в очереди и сработает на первом же шаге.
pub fn watch(
    time: Res<Time<Real>>,
    file: Option<ResMut<DataFile>>,
    mut sim_world: ResMut<SimWorld>,
) {
    let mut file = match file {
        Some(file) => file,
        // Прогон сценария.
        None => return,
    };
    file.timer.tick(time.delta());
    if !file.timer.just_finished() {
        return;
    }

    let now = read(&file.path);
    if now == file.seen {
        return;
    }

    // `and_then` разбирает текст, если он прочитан; ошибку чтения
    // передаёт дальше как есть.
    let parsed = now.as_ref().map_err(String::clone);
    let parsed = parsed.and_then(|text| parse(&file.path, text));
    file.seen = now;
    file.status = match parsed {
        Ok(game_data) => {
            file.game_data = game_data.clone();
            let tick = sim_world.world.tick;
            let command = Command::SetGameData(Box::new(game_data));
            sim_world.world.schedule_command(tick, command);
            DataStatus::Reloaded { tick: tick.raw() }
        }
        Err(message) => DataStatus::Broken { message },
    };
}

/// Строка оверлея. `None`: файл не менялся, показывать нечего.
pub fn status_line(status: &DataStatus) -> Option<String> {
    match status {
        DataStatus::Unchanged => None,
        DataStatus::Reloaded { tick } => Some(format!("Data: reloaded at tick {tick}")),
        DataStatus::Broken { message } => Some(format!("Data error, old values kept: {message}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use sim::fixed::Fixed;
    use sim::map::Map;

    const GAME_FILE: &str = include_str!("../../../data/game.txt");

    /// Файл во временной папке системы; у каждого теста свой. Удаляется,
    /// когда переменная выходит из области видимости.
    struct TemporaryFile {
        path: String,
    }

    impl TemporaryFile {
        fn new(test_name: &str) -> TemporaryFile {
            let name = format!("rts_data_{}_{test_name}.txt", std::process::id());
            let path = std::env::temp_dir().join(name);
            let file = TemporaryFile {
                path: path.to_str().expect("путь это текст").to_string(),
            };
            file.write(GAME_FILE);
            file
        }

        fn write(&self, text: &str) {
            std::fs::write(&self.path, text).expect("временная папка доступна");
        }
    }

    impl Drop for TemporaryFile {
        fn drop(&mut self) {
            // Файл мог удалить сам тест: ошибка здесь не важна.
            let _ = std::fs::remove_file(&self.path);
        }
    }

    /// Приложение без окна, в котором работает только `watch`. Один
    /// `update` это 0,3 с, поэтому два подряд заведомо читают файл.
    fn app_with(file: &TemporaryFile) -> App {
        let (data_file, game_data) = load(&file.path).expect("файл правильный");
        let world = sim::world::World::with_data(1, Map::new(8, 8), game_data);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                300,
            )))
            .insert_resource(SimWorld { world })
            .insert_resource(data_file)
            .add_systems(Update, watch);
        // Первый кадр: времени ещё не прошло.
        app.update();
        app
    }

    fn check_file(app: &mut App) {
        app.update();
        app.update();
    }

    fn queued_commands(app: &App) -> usize {
        app.world().resource::<SimWorld>().world.commands.len()
    }

    fn status(app: &App) -> DataStatus {
        // `clone`: ресурс остаётся в приложении.
        app.world().resource::<DataFile>().status.clone()
    }

    /// Файл игры, в котором вес пехоты заменён на 2.
    fn heavier_infantry() -> String {
        assert_eq!(GAME_FILE.matches("weight 1\n").count(), 1);
        GAME_FILE.replace("weight 1\n", "weight 2\n")
    }

    #[test]
    fn untouched_file_gives_no_commands() {
        let file = TemporaryFile::new("untouched");
        let mut app = app_with(&file);
        for _ in 0..5 {
            check_file(&mut app);
        }
        assert_eq!(queued_commands(&app), 0);
        assert_eq!(status(&app), DataStatus::Unchanged);
    }

    #[test]
    fn edited_file_gives_one_command_even_on_pause() {
        let file = TemporaryFile::new("edited");
        let mut app = app_with(&file);
        app.world_mut().resource_mut::<Time<Virtual>>().pause();
        file.write(&heavier_infantry());
        for _ in 0..5 {
            check_file(&mut app);
        }
        assert_eq!(queued_commands(&app), 1);
        assert_eq!(status(&app), DataStatus::Reloaded { tick: 0 });

        let mut sim_world = app.world_mut().resource_mut::<SimWorld>();
        sim_world.world.step();
        let weight = sim_world.world.game_data.infantry.weight;
        assert_eq!(weight, Fixed::from_int(2));
    }

    #[test]
    fn broken_file_keeps_the_old_data_until_it_is_fixed() {
        let file = TemporaryFile::new("broken");
        let mut app = app_with(&file);

        file.write("unit infantry\nspeed fast\n");
        check_file(&mut app);
        assert_eq!(queued_commands(&app), 0);
        match status(&app) {
            DataStatus::Broken { message } => {
                assert!(message.starts_with(&file.path), "{message}");
                assert!(message.contains("line "), "{message}");
            }
            other => panic!("ошибка не замечена: {other:?}"),
        }

        file.write(&heavier_infantry());
        check_file(&mut app);
        assert_eq!(queued_commands(&app), 1);
        assert_eq!(status(&app), DataStatus::Reloaded { tick: 0 });
    }

    #[test]
    fn last_good_data_is_remembered() {
        let file = TemporaryFile::new("last_good");
        let mut app = app_with(&file);
        let weight = |app: &App| app.world().resource::<DataFile>().game_data.infantry.weight;
        assert_eq!(weight(&app), Fixed::from_int(1));
        // Мир ещё не сделал ни шага, а новые числа уже здесь.
        file.write(&heavier_infantry());
        check_file(&mut app);
        assert_eq!(weight(&app), Fixed::from_int(2));
        file.write("unit infantry\nspeed fast\n");
        check_file(&mut app);
        assert_eq!(weight(&app), Fixed::from_int(2));
    }

    #[test]
    fn missing_file_is_an_error_at_start_and_a_message_later() {
        let file = TemporaryFile::new("missing");
        let mut app = app_with(&file);
        std::fs::remove_file(&file.path).expect("файл был");
        check_file(&mut app);
        assert_eq!(queued_commands(&app), 0);
        assert!(matches!(status(&app), DataStatus::Broken { .. }));

        match load(&file.path) {
            Ok(_) => panic!("файла нет, а он прочитан"),
            Err(message) => assert!(message.starts_with("cannot read '"), "{message}"),
        }
    }

    #[test]
    fn status_lines() {
        assert_eq!(status_line(&DataStatus::Unchanged), None);
        assert_eq!(
            status_line(&DataStatus::Reloaded { tick: 7 }),
            Some("Data: reloaded at tick 7".to_string())
        );
        let broken = DataStatus::Broken {
            message: "a.txt: line 3: oops".to_string(),
        };
        assert_eq!(
            status_line(&broken),
            Some("Data error, old values kept: a.txt: line 3: oops".to_string())
        );
    }
}
