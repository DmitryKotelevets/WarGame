//! Тест детерминизма на сценариях репозитория.
//!
//! Детерминизм значит: один и тот же сценарий даёт один и тот же мир,
//! сколько бы раз и на какой бы машине его ни прогнали. На этом стоят
//! реплеи и будущая сетевая игра, поэтому проверяется это автоматически.
//!
//! Способ простой. Для каждого сценария из папки `scenarios/` здесь
//! записан хеш, который должен получиться. `cargo test` запускается в CI
//! на macOS (ARM), Linux и Windows (x86-64), в отладочной и в выпускной
//! сборке. Если каждая система сошлась с одним и тем же числом, значит,
//! они сошлись и между собой.
//!
//! Числа в таблице это эталоны: они меняются только с согласия автора,
//! обычно вместе с `SIM_VERSION`, когда меняются правила симуляции.
//!
//! В модуле только тесты, в программу он не попадает.

use crate::parse::{Scenario, parse_scenario};
use crate::run::run_scenario;
use sim::hash::WorldHash;
use sim::map::Map;

/// Сценарии репозитория и хеши, которые они должны давать.
// Все числа пересчитаны в шаге 6.5: в хеш юнита вошли вид, курс
// и скорость. Сами прогоны не изменились: без новых полей в хеше
// сценарии давали прежние числа. В шаге 6.8.4 изменился только
// `hundred.txt`. В шаге 6.11.1 все числа пересчитаны снова: в хеш вошли
// номера групповых приказов. Прогоны изменились у шести сценариев, где
// едут группы (`hundred`, `vehicles`, `hills`, `spawn`, `gap`, `wall_side`):
// юниты одного приказа меняются местами.
// В шаге 6.13 числа пересчитаны ещё раз: в хеш вошёл пост юнита. Прогоны
// при этом не изменились.
// В шаге 7.1 в хеш вошли параметры юнитов и оружия. Прогоны изменились
// у четырёх сценариев, где пехота сталкивается с техникой (`hills`, `spawn`,
// `through`, `vehicles`): наложение делится по весу. Прогон идёт
// на образцовых параметрах из кода, правка `data/game.txt` чисел не меняет.
// В шаге 7.2.1 в хеш вошли сторона и здоровье юнита и наибольшее здоровье
// вида. Прогоны не изменились: без этих полей в хеше все числа прежние.
// В шаге 7.2.2 изменились правила для врагов. Прежние числа остались: во всех
// прежних сценариях сторона одна.
// В шаге 7.3 в хеш вошли состояние юнита и отсчёт «не продвигается».
// Прогон изменился только у `enemy_line.txt`: упёршиеся машины
// останавливаются. У остальных без новых полей в хеше числа прежние.
// В шаге 7.4 пересчитаны `enemy_line.txt` и `attack.txt`: стоящие берут
// цель сами, и выбирает её оценка. Там, где сторона одна, числа прежние.
// В шаге 7.5 в хеш вошли перезарядка юнита, скорость снаряда и сами снаряды.
// Прогоны юнитов не изменились: без этих полей в хеше все числа прежние.
// В шаге 7.6 пересчитаны `enemy_line.txt` и `attack.txt`: выстрелы отнимают
// здоровье, винтовка перезаряжается и берёт случайные числа, у снаряда
// появились урон и стрелявший. Там, где сторона одна, числа прежние.
// В шаге 7.7 пересчитаны `enemy_line.txt` и `attack.txt`: юниты гибнут,
// а в `attack.txt` цель погони теперь машина. Остальные числа прежние.
// В шаге 7.8.1 в хеш вошли остовы техники. Прогоны изменились только
// у `enemy_line.txt` и `attack.txt`, где гибнут машины. У остальных без
// списка остовов в хеше числа прежние.
// В шаге 7.8.3 в хеш вошли срок жизни остова и тик, в который он исчезнет.
// Прогоны не изменились: без этих полей в хеше все числа прежние.
// В шаге 7.9.1 в хеш вошёл режим юнита. Прогоны не изменились: без него
// все числа прежние.
// В шаге 7.9.2 в хеш вошли пределы погони. Прогоны изменились только
// у `enemy_line.txt` и `attack.txt`: стоящие без приказа подъезжают к врагу.
// У остальных без этих полей в хеше числа прежние.
// В шаге 8.1 в хеш вошли направление ствола и поворот башни. Прогоны
// изменились у `enemy_line.txt`, `attack.txt`, `battle.txt`
// и `wreck_pass.txt`: стоящая машина наводит башню, а не корпус. У остальных
// без этих полей в хеше числа прежние.
// В шаге 8.1.1 в хеш вошла цель, по которой юнит стреляет на ходу. Прогоны
// изменились у `enemy_line.txt` и `attack.txt`: там техника едет рядом
// с врагом. У остальных без этого поля в хеше числа прежние.
// В шаге 8.2.1 в хеш вошли броня видов и пробитие оружия и снаряда. Прогоны
// не изменились: в образцовых параметрах брони нет, и без новых полей в хеше
// все числа прежние.
// В шаге 8.3.1 в хеш вошли модули юнита и срок их ремонта. Прогон изменился
// только у `flank.txt`: модули есть лишь там, где есть броня. У остальных
// без этих полей в хеше числа прежние.
// В шаге 8.4 в хеш вошла угроза, к которой танк стоит лбом. Изменились
// только `flank.txt` и `modules.txt`: они переделаны под новое правило.
// У остальных без этого поля в хеше числа прежние.
// В шаге 8.4.1 в хеш вошёл заданный курс юнита. Прогоны не изменились: без
// этого поля в хеше все числа прежние.
// В шаге 8.5.1 в хеш вошли броня крыши, навесная часть оружия и снаряда.
// Прогоны не изменились: без этих полей в хеше все числа прежние.
// В шаге 8.5.2 в хеш вошли параметры артиллерии и её гаубица. Прогоны
// не изменились: без них в хеше все числа прежние.
// В шаге 8.6.1 прямой выстрел стали останавливать стены и остовы. Новых
// полей в хеше нет. Изменился только `flank.txt`: остов закрывал танку
// следующих врагов, и танк заходит теперь наискосок.
// В шаге 8.6.2 юниты перестали стрелять через своих. Новых полей в хеше нет.
// Изменились только `enemy_line.txt` и `battle.txt`, где бьются отрядами.
// В шаге 9.1 в хеш вошёл размер отряда. Прогоны не изменились: в образцовых
// параметрах пехота это отряд из одного, и без этого поля в хеше все числа
// прежние.
// В шаге 9.2.1 у отряда появились потери по одному и перезарядка по числу
// живых. Новых полей в хеше нет, отряд из одного живёт как раньше, и все
// прежние числа остались. Добавлен `squads.txt`.
// В шаге 9.4 у юнита появилось состояние «идёт в укрытие». В прежних
// сценариях в него никто не попадает, и числа остались. Добавлен
// `take_cover.txt`.
const REFERENCE_HASHES: [(&str, u64); 27] = [
    // Тот же мир, что в тесте `reference_hash_with_commands` в `sim`.
    ("two_units.txt", 0xbf12_3d5b_4ef8_8c36),
    // Посчитан самой программой (macOS, ARM) в шаге 2.11,
    // пересчитан в шаге 4.3 (карта вошла в хеш) и в шаге 4.9 (в хеш
    // юнита вошёл путь) и в шаге 6.2 (в хеш юнита вошёл радиус, юниты
    // сталкиваются), в шаге 6.3 (юниты объезжают друг друга)
    // и в шаге 6.5 (в хеш юнита вошли вид, курс и скорость).
    // Независимой сверки нет: число подтверждается тем, что его дают
    // все три системы в обеих сборках.
    ("crossing.txt", 0xfc30_87c6_652a_2949),
    // Карта с препятствиями и высотами из `maps/example.txt`. Посчитан
    // самой программой (macOS, ARM) в шаге 4.4, пересчитан в шаге 4.9:
    // юнит 0 теперь обходит стену, в шаге 6.2 (радиус в хеше)
    // в шаге 6.9 (юнит срезает поворот, когда видна следующая точка)
    // и в шаге 6.12.2 (корпус не заходит в стену). Независимой сверки нет.
    ("on_example_map.txt", 0xfc49_cbd5_05d7_f9eb),
    // Столкновения: встречная пара и десять юнитов в одну точку.
    // Посчитан самой программой (macOS, ARM) в шаге 6.2, пересчитан
    // в шаге 6.3 (избегание). Независимой сверки нет.
    ("collide.txt", 0xa92b_7b56_72ee_0f37),
    // Избегание: два встречных потока по 10 юнитов. Посчитан самой
    // программой (macOS, ARM) в шаге 6.3. Независимой сверки нет.
    ("streams.txt", 0xd725_4831_3d59_a11e),
    // Групповой приказ: сто юнитов едут в одну точку и встают блоком.
    // Критерий вехи 6. Посчитан самой программой (macOS, ARM)
    // в шаге 6.4.1, пересчитан в шаге 6.8.4 (один поиск пути на группу,
    // пути раздаются по 50 за тик) и в шаге 6.12.2 (раздаются по 20).
    // Независимой сверки нет.
    ("hundred.txt", 0xc003_a7fc_0928_30fb),
    // Техника и пехота: 12 единиц техники едут группой, пересекают путь
    // пехоты и возвращаются с разворотом на месте. Посчитан самой
    // программой (macOS, ARM) в шаге 6.5.1. Независимой сверки нет.
    ("vehicles.txt", 0x2b64_c749_826f_d3dd),
    // Техника и пехота въезжают на холм карты `maps/field.txt`
    // и возвращаются. Сценарий сделан для клиента (наклон корпуса
    // по рельефу, шаг 6.5.4); эталон нужен, потому что он нужен каждому
    // файлу в `scenarios/`. Посчитан самой программой (macOS, ARM)
    // в шаге 6.5.4. Независимой сверки нет.
    ("hills.txt", 0xdfc4_9e19_1783_e22e),
    // Юниты создаются по ходу прогона строками `spawn`: в разных точках,
    // шестеро в одной, один в занятом месте, две команды пропускаются
    // (стена и край карты). Посчитан самой программой (macOS, ARM)
    // в шаге 6.6.1, пересчитан в шаге 6.11 (юнит не въезжает в стену,
    // а обходит её) и в шаге 6.12.2 (корпус не заходит в стену).
    // Независимой сверки нет.
    ("spawn.txt", 0x6b7b_659f_e045_60ac),
    // Группа техники проходит через узкий проход в стене и не застревает
    // у точки поворота. Посчитан самой программой (macOS, ARM)
    // в шаге 6.9, пересчитан в шагах 6.11 и 6.12.2. Независимой
    // сверки нет.
    ("gap.txt", 0x6686_463f_c7fa_b194),
    // Группа техники встаёт строем вплотную к стене: избегание
    // не отворачивает машину в стену. Посчитан самой программой
    // (macOS, ARM) в шаге 6.10, пересчитан в шагах 6.11 и 6.12.2
    // (корпус не заходит в стену, 1200 тиков вместо 900). Независимой
    // сверки нет.
    ("wall_side.txt", 0x7743_4ba8_945c_9b78),
    // Колонна проезжает сквозь строй пехоты, сбитые возвращаются на места.
    // Посчитан самой программой (macOS, ARM) в шаге 6.13. Независимой
    // сверки нет.
    ("through.txt", 0x37ae_8e48_120d_5d1b),
    // Техника упирается в шеренгу врага и сквозь неё не проходит. Посчитан
    // самой программой (macOS, ARM) в шаге 7.2.2. Независимой сверки нет.
    ("enemy_line.txt", 0x438c_e053_a195_c4ff),
    // Приказы атаки. Посчитан самой программой (macOS, ARM) в шаге 7.3.
    // Независимой сверки нет, поведение проверяет тест ниже.
    ("attack.txt", 0x48dd_19c3_1e8f_4a4a),
    // Бой двух отрядов до победы, критерий вехи 7. Посчитан самой
    // программой (macOS, ARM) в шаге 7.12, как и два следующих. Независимой
    // сверки нет, поведение проверяет `battle_tests.rs`.
    ("battle.txt", 0x7b8f_390b_19da_cfd0),
    // Четыре режима: погоня, возвращение, «держать позицию», «не стрелять».
    ("stances.txt", 0x9910_d735_c55e_02cb),
    // Остовы закрывают проход, исчезают, и группа едет через него.
    ("wreck_pass.txt", 0xc460_70bb_8642_85f1),
    // Стрельба на ходу: танк, пехотинец и танк в режиме «не стрелять» едут
    // мимо врагов. Посчитан самой программой (macOS, ARM) в шаге 8.1.1.
    // Независимой сверки нет, поведение проверяет `battle_tests.rs`.
    ("drive_by.txt", 0x293d_fc4a_0d08_42a9),
    // Броня: двое танков против трёх, в лоб и с борта. Посчитан самой
    // программой (macOS, ARM) в шаге 8.2.2, сцены переделаны в шагах 8.4
    // и 8.6.1.
    // Независимой сверки нет, поведение проверяет `battle_tests.rs`.
    ("flank.txt", 0xe3b1_6551_c09f_92c3),
    // Модули: у трёх танков выбиты гусеница, двигатель и орудие, экипажи их
    // чинят. Посчитан самой программой (macOS, ARM) в шаге 8.3.2,
    // третья пара и сид сменились в шаге 8.4. Независимой сверки нет,
    // поведение проверяет `battle_tests.rs`.
    ("modules.txt", 0x58d5_e22b_9b39_150f),
    // Заданный курс: группа встаёт лицом на север, танки отворачиваются
    // к проезжающей угрозе и возвращаются. Посчитан самой программой
    // (macOS, ARM) в шаге 8.4.1. Независимой сверки нет, поведение
    // проверяет `battle_tests.rs`.
    ("facing.txt", 0x5f3c_0c43_d662_af05),
    // Артиллерия: одна гаубица бьёт через стену, другая гибнет от пехоты,
    // подошедшей вплотную. Посчитан самой программой (macOS, ARM)
    // в шаге 8.5.2. Независимой сверки нет, поведение проверяет
    // `artillery_tests.rs`.
    ("artillery.txt", 0x687d_c919_5277_8197),
    // Линия огня: танк за стеной молчит, гаубица рядом бьёт поверх, второй
    // танк стену объезжает. Посчитан самой программой (macOS, ARM)
    // в шаге 8.6.1. Независимой сверки нет, поведение проверяет
    // `line_of_fire_tests.rs`.
    ("line_of_fire.txt", 0xaf40_7c96_4ec4_4b5c),
    // Свои на линии огня: задний танк по приказу выезжает из-за переднего,
    // гаубица ждёт, пока свой отъедет от её врага. Посчитан самой программой
    // (macOS, ARM) в шаге 8.6.2. Независимой сверки нет, поведение проверяет
    // `friends_in_line_tests.rs`.
    ("friends_in_line.txt", 0x0428_a1da_b4bc_6815),
    // Отряды: двое против одного, танк и гаубица по отряду. Посчитан самой
    // программой (macOS, ARM) в шаге 9.2.1. Независимой сверки нет,
    // поведение проверяет `squads_tests.rs`.
    ("squads.txt", 0x4cce_9386_294c_bbfb),
    // Низкая стенка и кусты: огонь поверх стенки, тишина через высокую
    // стену, ход через кусты. Посчитан самой программой (macOS, ARM)
    // в шаге 9.3.1. Независимой сверки нет, поведение проверяет
    // `low_wall_tests.rs`.
    ("low_wall.txt", 0x607c_00eb_ed24_765d),
    // Отряды сами встают за стенку и в кусты. Посчитан самой программой
    // (macOS, ARM) в шаге 9.4. Независимой сверки нет, поведение проверяет
    // `take_cover_tests.rs`.
    ("take_cover.txt", 0xcf08_a665_68d3_aeb8),
];

/// Папка `scenarios/` в корне репозитория. `CARGO_MANIFEST_DIR` это
/// папка крейта `scenario`, от неё два уровня вверх.
fn scenarios_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios")
}

/// Читает и разбирает сценарий из папки `scenarios/` и карту, которую
/// он называет строкой `map`. Видна крейту: ею пользуются и тесты боя
/// (`battle_tests.rs`).
pub(crate) fn load(file_name: &str) -> (Scenario, Map) {
    let path = scenarios_dir().join(file_name);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => panic!("не читается {}: {error}", path.display()),
    };
    let scenario = match parse_scenario(&text) {
        Ok(scenario) => scenario,
        Err(message) => panic!("{file_name}: {message}"),
    };

    // Путь к карте в сценарии записан от корня репозитория.
    let map_path = scenarios_dir().join("..").join(&scenario.map_path);
    let map_text = match std::fs::read_to_string(&map_path) {
        Ok(map_text) => map_text,
        Err(error) => panic!("не читается {}: {error}", map_path.display()),
    };
    let map = match sim::map_text::parse_map(&map_text) {
        Ok(map) => map,
        Err(message) => panic!("{}: {message}", scenario.map_path),
    };

    (scenario, map)
}

#[test]
fn every_scenario_gives_its_reference_hash_twice() {
    for (file_name, expected) in REFERENCE_HASHES {
        let (scenario, map) = load(file_name);

        let first = run_scenario(&scenario, &map);
        let second = run_scenario(&scenario, &map);
        // Два прогона в одной программе: ловит состояние вне мира
        // и порядок обхода, который меняется от запуска к запуску.
        assert_eq!(first, second, "{file_name}: два прогона разошлись");
        // Сверка с числом из таблицы: ловит разницу между машинами
        // и сборками.
        assert_eq!(
            first.hash,
            WorldHash::from_raw(expected),
            "{file_name}: хеш не равен эталону"
        );
    }
}

#[test]
fn every_scenario_file_is_in_the_table() {
    let entries = match std::fs::read_dir(scenarios_dir()) {
        Ok(entries) => entries,
        Err(error) => panic!("не читается папка scenarios: {error}"),
    };

    let mut file_count = 0;
    for entry in entries {
        let entry = entry.expect("запись папки читается");
        let file_name = entry.file_name();
        let file_name = file_name.to_string_lossy();
        if !file_name.ends_with(".txt") {
            continue;
        }
        file_count += 1;

        let mut in_table = false;
        for (table_name, _) in REFERENCE_HASHES {
            if table_name == file_name {
                in_table = true;
            }
        }
        assert!(
            in_table,
            "сценарий {file_name} есть в папке, но его нет в REFERENCE_HASHES"
        );
    }

    // Каждый файл есть в таблице, и файлов столько же, сколько строк:
    // значит, и каждая строка таблицы указывает на свой файл.
    assert_eq!(file_count, REFERENCE_HASHES.len());
}

#[test]
fn crossing_scenario_is_long_and_all_its_moves_come_due() {
    let (scenario, _map) = load("crossing.txt");
    assert_eq!(scenario.ticks, 600);
    assert_eq!(scenario.units.len(), 8);
    assert!(scenario.orders.len() >= 20);
    for order in &scenario.orders {
        assert!(order.tick.raw() < scenario.ticks);
    }
}

#[test]
fn example_map_scenario_runs_on_a_map_with_walls_and_hills() {
    // Сценарий нужен ради карты: если её подменить ровной, тест
    // на эталонный хеш потерял бы смысл.
    let (scenario, map) = load("on_example_map.txt");
    assert_eq!(scenario.map_path, "maps/example.txt");
    assert_ne!(map, Map::new(map.size_x(), map.size_y()));
    // Все юниты стоят внутри карты.
    for unit in &scenario.units {
        assert!(map.cell_at(unit.position).is_some());
    }
}

#[test]
fn hundred_scenario_is_one_group_order_and_everyone_arrives() {
    let (scenario, map) = load("hundred.txt");
    assert_eq!(scenario.units.len(), 100);
    assert_eq!(scenario.orders.len(), 1);

    // Прогон руками, а не `run_scenario`: нужен сам мир, а не сводка.
    let mut world = crate::run::build_world(&scenario, map);
    for _ in 0..scenario.ticks {
        world.step();
    }

    // Все доехали и стоят: путь пуст у каждого, запросов пути не осталось.
    assert_eq!(world.units.len(), 100);
    for unit in world.units.iter() {
        assert!(unit.path.is_empty(), "{:?} ещё едет", unit.id);
    }
    assert!(world.path_queue.is_empty());
}

#[test]
fn vehicles_scenario_has_both_kinds_and_everyone_arrives() {
    let (scenario, map) = load("vehicles.txt");
    assert_eq!(scenario.units.len(), 20);

    // Прогон руками, а не `run_scenario`: нужен сам мир, а не сводка.
    let mut world = crate::run::build_world(&scenario, map);

    let mut vehicle_count = 0;
    let mut infantry_count = 0;
    for unit in world.units.iter() {
        match unit.kind {
            sim::unit::UnitKind::Vehicle => vehicle_count += 1,
            sim::unit::UnitKind::Infantry => infantry_count += 1,
            sim::unit::UnitKind::Artillery => panic!("артиллерии в этом сценарии нет"),
        }
    }
    assert_eq!(vehicle_count, 12);
    assert_eq!(infantry_count, 8);

    // Перед приказом назад техника уже уехала от старта: разворот
    // в сценарии настоящий, а не приказ стоящим на месте.
    for _ in 0..450 {
        world.step();
    }
    for unit in world.units.iter() {
        assert!(
            unit.position.x > sim::fixed::Fixed::from_int(60),
            "{:?} не доехал до середины пути",
            unit.id
        );
    }

    for _ in 450..scenario.ticks {
        world.step();
    }
    // Все доехали и стоят: путь пуст, скорость ноль, запросов пути нет.
    for unit in world.units.iter() {
        assert!(unit.path.is_empty(), "{:?} ещё едет", unit.id);
        assert_eq!(unit.speed, sim::fixed::Fixed::ZERO);
    }
    assert!(world.path_queue.is_empty());
}

#[test]
fn gap_scenario_leaves_nobody_at_the_gap() {
    let (scenario, map) = load("gap.txt");
    assert_eq!(scenario.units.len(), 11);

    let mut world = crate::run::build_world(&scenario, map);
    for _ in 0..scenario.ticks {
        world.step();
    }

    for unit in world.units.iter() {
        assert!(
            unit.path.is_empty(),
            "{:?} застрял в {:?}",
            unit.id,
            unit.position
        );
        // Техника за стеной, а не просто потеряла путь.
        if unit.kind == sim::unit::UnitKind::Vehicle {
            assert!(unit.position.y < sim::fixed::Fixed::from_int(10));
        }
    }
    assert!(world.path_queue.is_empty());
}

#[test]
fn wall_side_scenario_leaves_nobody_on_the_way() {
    let (scenario, map) = load("wall_side.txt");
    assert_eq!(scenario.units.len(), 11);

    let mut world = crate::run::build_world(&scenario, map);
    for _ in 0..scenario.ticks {
        world.step();
    }

    for unit in world.units.iter() {
        assert!(
            unit.path.is_empty(),
            "{:?} застрял в {:?}",
            unit.id,
            unit.position
        );
        // Техника у стены (y от 40 до 42), а не просто потеряла путь.
        if unit.kind == sim::unit::UnitKind::Vehicle {
            assert!(unit.position.y < sim::fixed::Fixed::from_int(45));
        }
    }
    assert!(world.path_queue.is_empty());
}

#[test]
fn wall_side_scenario_fills_the_places_of_the_formation() {
    let (scenario, map) = load("wall_side.txt");
    // Точка приказа из сценария, шесть машин.
    let target = sim::vec2::Vec2Fixed::from_ints(78, 39);
    let mut free_places = sim::formation::formation_points(&map, target, 6);

    let mut world = crate::run::build_world(&scenario, map);
    // Половина сценария: до шага 6.11.1 последняя машина доезжала
    // на 1007-м тике, а сбитая с места стояла в 7 м от него.
    for _ in 0..600 {
        world.step();
    }

    for unit in world.units.iter() {
        if unit.kind != sim::unit::UnitKind::Vehicle {
            continue;
        }
        assert!(unit.path.is_empty(), "{:?} ещё едет", unit.id);
        // Каждое место засчитывается одной машине: найденное убирается.
        let found = free_places
            .iter()
            .position(|place| (*place - unit.position).length() <= sim::fixed::Fixed::ONE);
        match found {
            Some(number) => {
                free_places.remove(number);
            }
            None => panic!("{:?} стоит не на месте строя: {:?}", unit.id, unit.position),
        }
    }
    assert!(free_places.is_empty());
}

#[test]
fn through_scenario_leaves_the_formation_as_it_was() {
    let (scenario, map) = load("through.txt");
    let mut world = crate::run::build_world(&scenario, map);

    // Наибольшее число сбитых пехотинцев по ходу прогона: без него тест
    // прошёл бы и там, где машины строй просто объехали.
    let mut most_displaced = 0;
    for _ in 0..scenario.ticks {
        world.step();
        most_displaced = most_displaced.max(displaced_infantry(&world, &scenario));
    }

    assert!(most_displaced >= 10, "сбито только {most_displaced}");
    assert_eq!(displaced_infantry(&world, &scenario), 0);
    for unit in world.units.iter() {
        assert!(unit.path.is_empty(), "{:?} ещё едет", unit.id);
    }
}

/// Погиб ли кто-нибудь в последнем тике.
fn has_somebody_died(world: &sim::world::World) -> bool {
    world
        .events
        .iter()
        .any(|event| matches!(event, sim::event::WorldEvent::Died(_)))
}

#[test]
fn enemy_line_scenario_lets_nobody_through_while_everyone_is_alive() {
    let (scenario, map) = load("enemy_line.txt");
    let mut world = crate::run::build_world(&scenario, map);
    // Тест о шеренге, которая стоит на месте. С погоней её края сами
    // подъезжают к машинам.
    world.game_data.defensive_chase = sim::fixed::Fixed::ZERO;
    // Машины стреляют и на ходу: они пробили бы шеренгу раньше, чем
    // доехали до неё.
    for unit in world.units.iter_mut() {
        if unit.side == sim::unit::Side::First {
            unit.stance = sim::stance::Stance::HoldFire;
        }
    }
    let line_x = sim::fixed::Fixed::from_int(70);
    let mut nearest = sim::fixed::Fixed::ZERO;
    // После первой гибели в шеренге брешь, и проехать в неё можно.
    // Правило без гибели дольше проверяют тесты `sim::enemy_hold`.
    let mut ticks_together = 0;
    loop {
        world.step();
        if has_somebody_died(&world) {
            break;
        }
        ticks_together += 1;
        assert!(ticks_together < scenario.ticks, "никто не погиб");
        for (unit, start) in world.units.iter().zip(&scenario.units) {
            match unit.side {
                sim::unit::Side::Second => assert_eq!(unit.position, start.position),
                sim::unit::Side::First => {
                    assert!(unit.position.x < line_x, "{:?} прошёл насквозь", unit.id);
                    nearest = nearest.max(unit.position.x);
                }
            }
        }
    }
    // Машины доехали до шеренги и давили на неё, а не застряли по дороге.
    assert!(nearest > sim::fixed::Fixed::from_int(67), "{nearest:?}");
    assert!(ticks_together > 180, "{ticks_together}");
}

#[test]
fn attack_scenario_shells_hit_the_standing_target() {
    let (scenario, map) = load("attack.txt");
    let mut world = crate::run::build_world(&scenario, map);
    let mut longest_flight = 0;
    let mut shells_seen = 0;
    // До тика 250 цель стоит.
    for _ in 0..250 {
        world.step();
        for shell in &world.shells {
            // Полный полёт это 16 тиков, первый из них уже прошёл.
            longest_flight = longest_flight.max(16 - shell.ticks_left);
            shells_seen += 1;
        }
    }
    assert!(shells_seen > 0, "ни одного снаряда");
    // Дальность 40 м по 4 м за тик: до цели не больше десяти тиков. Промах
    // летел бы пятнадцать.
    assert!(longest_flight <= 10, "{longest_flight}");
}

#[test]
fn attack_scenario_shows_both_orders_and_death() {
    use sim::unit::{AttackReason, UnitId, UnitState};

    let (scenario, map) = load("attack.txt");
    let mut world = crate::run::build_world(&scenario, map);
    let ids: Vec<UnitId> = world.units.iter().map(|unit| unit.id).collect();
    let run_until = |world: &mut sim::world::World, tick: u32| {
        while world.tick.raw() < tick {
            world.step();
        }
    };
    let unit = |world: &sim::world::World, number: usize| {
        world.units.get(ids[number]).expect("юнит жив").clone()
    };
    let attacking = UnitState::Attacking {
        target: ids[0],
        reason: AttackReason::Ordered,
    };

    // Перед уходом цели: машины стоят и стреляют, пехота встала у шеренги.
    run_until(&mut world, 250);
    for number in 4..=5 {
        assert_eq!(unit(&world, number).state, attacking, "юнит {number}");
        assert!(unit(&world, number).path.is_empty());
    }
    for number in 6..=9 {
        match unit(&world, number).state {
            UnitState::Attacking {
                target,
                reason: AttackReason::OnTheMove { .. },
            } => assert!(ids[1..=3].contains(&target)),
            other => panic!("юнит {number}: {other:?}"),
        }
    }

    // Цель уехала с дальности: машины едут за ней. Подъехав, они встают,
    // и на тике 380 едут обе.
    run_until(&mut world, 380);
    for number in 4..=5 {
        assert_eq!(unit(&world, number).state, attacking, "юнит {number}");
        assert!(!unit(&world, number).path.is_empty());
    }

    // В конце враги мертвы, машины встали там, где добили цель, а живая
    // пехота дошла до места.
    run_until(&mut world, scenario.ticks);
    for (number, id) in ids.iter().enumerate().take(4) {
        assert!(world.units.get(*id).is_none(), "враг {number} жив");
    }
    for number in 4..=5 {
        let vehicle = unit(&world, number);
        assert!(matches!(vehicle.state, UnitState::Standing { .. }));
        assert!(vehicle.position.x < sim::fixed::Fixed::from_int(80));
    }
    let mut arrived = 0;
    for id in &ids[6..=9] {
        if let Some(soldier) = world.units.get(*id) {
            assert!(matches!(soldier.state, UnitState::Standing { .. }));
            assert!(soldier.position.x > sim::fixed::Fixed::from_int(90));
            arrived += 1;
        }
    }
    assert!(arrived >= 2, "дошло {arrived}");
}

/// Сколько пехотинцев стоит дальше 1/2 м от точки, где их поставил
/// сценарий. Номера юнитов мира идут в порядке строк сценария.
fn displaced_infantry(world: &sim::world::World, scenario: &Scenario) -> usize {
    let mut count = 0;
    for (unit, start) in world.units.iter().zip(&scenario.units) {
        let distance = (unit.position - start.position).length();
        if unit.kind == sim::unit::UnitKind::Infantry
            && distance > sim::fixed::Fixed::from_ratio(1, 2)
        {
            count += 1;
        }
    }
    count
}

#[test]
fn no_unit_is_ever_inside_a_wall() {
    for (file_name, _) in REFERENCE_HASHES {
        let (scenario, map) = load(file_name);
        // Стены начальной карты. Остова здесь нет: он появляется рядом
        // с живыми, и корпус соседа в первый миг может его задевать.
        // `clone`: сама карта уходит в мир и там меняется.
        let walls = map.clone();
        let mut world = crate::run::build_world(&scenario, map);
        for _ in 0..scenario.ticks {
            world.step();
            for unit in world.units.iter() {
                // Не только центр, но и корпус: касание разрешено,
                // допуск 1/64 на округление. Вне карты стен нет.
                let overlap = sim::wall_push::wall_overlap(&walls, unit.position, unit.radius);
                assert!(
                    overlap <= sim::fixed::Fixed::from_ratio(1, 64),
                    "{file_name}, тик {:?}: {:?} корпусом в стене, {:?}",
                    world.tick,
                    unit.id,
                    unit.position
                );
            }
        }
    }
}
