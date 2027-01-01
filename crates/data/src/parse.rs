//! Разбор файла параметров.
//!
//! Файл это записи. Запись начинается строкой `unit <вид>`,
//! `weapon <имя>`, `wreck vehicle` или `stance <режим>`, дальше идут её
//! параметры, по одному в строке:
//!
//! ```text
//! weapon cannon
//!     range 40           # дальность, м
//!     reload 4           # секунд между выстрелами
//!     damage 60          # урон попадания, целое
//!     penetration 100    # какую броню пробивает, целое
//!     shell_speed 120    # скорость снаряда, м/с, или instant
//!     blast_radius none  # радиус взрыва, м; none: оружие бьёт прямо
//!     scatter none       # разброс на полной дальности, м, или none
//!     min_range none     # наименьшая дальность навеса, м, или none
//!
//! unit vehicle           # infantry, vehicle и artillery, все обязательны
//!     speed 7.5          # м/с
//!     acceleration 7.5   # м/с за секунду, или instant
//!     turn 90            # поворот корпуса, градусов в секунду, или instant
//!     turret 60          # поворот башни, так же, или none: башни нет
//!     weight 20
//!     weapon cannon      # имя оружия, или none
//!     health 300         # здоровье целого юнита, целое
//!     armor_front 150    # броня лба, борта, кормы и крыши, целые
//!     armor_side 80
//!     armor_rear 40
//!     armor_top 30
//!     module_repair 25   # секунд чинится выбитый модуль, или none: модулей нет
//!     squad none         # бойцов в целом отряде, или none: это не отряд
//!
//! wreck vehicle          # остов техники и артиллерии, обязателен
//!     lifetime 60        # сколько секунд он лежит
//!
//! stance defensive       # defensive и aggressive, оба обязательны
//!     chase 10           # как далеко от поста юнит едет к врагу сам, м
//! ```
//!
//! Отступы для красоты, порядок записей и параметров не важен. Всё после
//! `#` это комментарий. Числа десятичные, до трёх знаков после точки.
//!
//! Все параметры записи обязательны, лишние и повторные это ошибка: ни один
//! пропуск не заменяется числом «по умолчанию», иначе опечатка в имени
//! параметра осталась бы незамеченной.
//!
//! Слово `weapon` стоит и в начале записи, и внутри записи `unit`. Различает
//! их место: внутри `unit`, где оружие ещё не названо, это параметр.
//! Поэтому второй `weapon` в той же записи начал бы новую запись, и ошибка
//! скажет, что у неё нет `range`.
//!
//! Формат свой и разбирается вручную, как у карты и сценария: ради четырёх
//! видов записей новый внешний крейт не нужен.

use crate::turn::turning_from_speed;
use sim::armor::Armor;
use sim::fixed::Fixed;
use sim::game_data::{GameData, LobStats, WeaponId, WeaponStats};
use sim::unit_stats::{Turning, UnitStats};

/// Тиков в секунду числом, которое можно умножать на `i32`.
const TICKS: i32 = sim::TICKS_PER_SECOND as i32;

/// Наибольшее число в файле. Больше ни одному параметру не нужно, а так
/// умножения ниже заведомо помещаются в `i32`.
const MAX_NUMBER: i32 = 100_000;

/// Что описывает запись.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RecordKind {
    Unit,
    Weapon,
    Wreck,
    Stance,
}

/// Строка параметра: имя и значение, ещё текстом.
///
/// `'a` это время жизни исходного текста файла: слова не копируются,
/// а показывают прямо в него.
struct Field<'a> {
    name: &'a str,
    value: &'a str,
    line_number: usize,
}

/// Запись целиком, ещё не разобранная на числа.
struct Record<'a> {
    kind: RecordKind,
    name: &'a str,
    line_number: usize,
    fields: Vec<Field<'a>>,
}

/// Разбирает текст файла параметров. Ошибка это готовое сообщение для
/// человека на английском, с номером строки, если ошибка в конкретной
/// строке.
pub fn parse_game_data(text: &str) -> Result<GameData, String> {
    let records = split_into_records(text)?;
    check_names_are_unique(&records)?;

    // Сначала оружие: юниты ссылаются на него по имени, а запись юнита
    // может стоять в файле раньше.
    let mut weapon_names = Vec::new();
    let mut weapons = Vec::new();
    for record in &records {
        if record.kind == RecordKind::Weapon {
            weapon_names.push(record.name);
            weapons.push(parse_weapon(record)?);
        }
    }

    let mut infantry: Option<UnitStats> = None;
    let mut vehicle: Option<UnitStats> = None;
    let mut artillery: Option<UnitStats> = None;
    for record in &records {
        if record.kind != RecordKind::Unit {
            continue;
        }
        let stats = parse_unit(record, &weapon_names)?;
        match record.name {
            "infantry" => infantry = Some(stats),
            "vehicle" => vehicle = Some(stats),
            "artillery" => artillery = Some(stats),
            unknown => {
                return Err(format!(
                    "line {}: unknown unit kind '{unknown}', \
                     expected 'infantry', 'vehicle' or 'artillery'",
                    record.line_number
                ));
            }
        }
    }

    let mut wreck_ticks: Option<u32> = None;
    for record in &records {
        if record.kind == RecordKind::Wreck {
            wreck_ticks = Some(parse_wreck(record)?);
        }
    }

    let mut defensive_chase: Option<Fixed> = None;
    let mut aggressive_chase: Option<Fixed> = None;
    for record in &records {
        if record.kind != RecordKind::Stance {
            continue;
        }
        let chase = parse_chase(record)?;
        match record.name {
            "defensive" => defensive_chase = Some(chase),
            "aggressive" => aggressive_chase = Some(chase),
            unknown => {
                return Err(format!(
                    "line {}: unknown stance '{unknown}', expected 'defensive' or 'aggressive'",
                    record.line_number
                ));
            }
        }
    }

    let game_data = GameData {
        infantry: match infantry {
            Some(stats) => stats,
            None => return Err("there is no 'unit infantry' record".to_string()),
        },
        vehicle: match vehicle {
            Some(stats) => stats,
            None => return Err("there is no 'unit vehicle' record".to_string()),
        },
        artillery: match artillery {
            Some(stats) => stats,
            None => return Err("there is no 'unit artillery' record".to_string()),
        },
        weapons,
        wreck_ticks: match wreck_ticks {
            Some(ticks) => ticks,
            None => return Err("there is no 'wreck vehicle' record".to_string()),
        },
        defensive_chase: match defensive_chase {
            Some(chase) => chase,
            None => return Err("there is no 'stance defensive' record".to_string()),
        },
        aggressive_chase: match aggressive_chase {
            Some(chase) => chase,
            None => return Err("there is no 'stance aggressive' record".to_string()),
        },
    };
    // Границы чисел знает симуляция, второго списка границ здесь нет.
    game_data.check()?;
    Ok(game_data)
}

/// Делит текст на записи. Что параметры правильные, здесь не проверяется.
fn split_into_records(text: &str) -> Result<Vec<Record<'_>>, String> {
    let mut records: Vec<Record> = Vec::new();

    for (index, line) in text.lines().enumerate() {
        // Люди считают строки с единицы.
        let line_number = index + 1;
        let content = match line.find('#') {
            Some(comment_start) => &line[..comment_start],
            None => line,
        };
        let words: Vec<&str> = content.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        if words.len() != 2 {
            return Err(format!(
                "line {line_number}: expected two words, '<parameter> <value>'"
            ));
        }

        // Начало записи или параметр. Слово `weapon` внутри записи юнита,
        // у которого оружия ещё нет, это параметр.
        let new_record = match words[0] {
            "unit" => Some(RecordKind::Unit),
            "wreck" => Some(RecordKind::Wreck),
            "stance" => Some(RecordKind::Stance),
            "weapon" => match records.last() {
                Some(last) if last.kind == RecordKind::Unit && !has_field(last, "weapon") => None,
                Some(_) | None => Some(RecordKind::Weapon),
            },
            _ => None,
        };
        if let Some(kind) = new_record {
            records.push(Record {
                kind,
                name: words[1],
                line_number,
                fields: Vec::new(),
            });
            continue;
        }

        match records.last_mut() {
            Some(record) => {
                if has_field(record, words[0]) {
                    return Err(format!("line {line_number}: '{}' is given twice", words[0]));
                }
                record.fields.push(Field {
                    name: words[0],
                    value: words[1],
                    line_number,
                });
            }
            None => {
                return Err(format!(
                    "line {line_number}: '{}' stands before the first 'unit', 'weapon', 'wreck' or 'stance' record",
                    words[0]
                ));
            }
        }
    }

    Ok(records)
}

/// Есть ли у записи параметр с таким именем.
fn has_field(record: &Record, name: &str) -> bool {
    record.fields.iter().any(|field| field.name == name)
}

/// Две записи об одном и том же это ошибка: иначе вторая тихо отменила бы
/// первую.
fn check_names_are_unique(records: &[Record]) -> Result<(), String> {
    for (index, record) in records.iter().enumerate() {
        for earlier in &records[..index] {
            if earlier.kind == record.kind && earlier.name == record.name {
                return Err(format!(
                    "line {}: '{}' is described twice, first on line {}",
                    record.line_number, record.name, earlier.line_number
                ));
            }
        }
        // `none` в записи юнита значит «без оружия».
        if record.kind == RecordKind::Weapon && record.name == "none" {
            return Err(format!(
                "line {}: a weapon cannot be named 'none'",
                record.line_number
            ));
        }
    }
    Ok(())
}

/// Запись `weapon`.
fn parse_weapon(record: &Record) -> Result<WeaponStats, String> {
    check_field_names(
        record,
        &[
            "range",
            "reload",
            "damage",
            "penetration",
            "shell_speed",
            "blast_radius",
            "scatter",
            "min_range",
        ],
    )?;
    let range = parse_thousandths(field(record, "range")?)?;
    let shell_field = field(record, "shell_speed")?;
    let shell_speed = if shell_field.value == "instant" {
        None
    } else {
        // м/с в единицы за тик, как скорость юнита.
        let speed = parse_thousandths(shell_field)?;
        Some(Fixed::from_ratio(speed, 1000 * TICKS))
    };

    Ok(WeaponStats {
        range: Fixed::from_ratio(range, 1000),
        reload_ticks: parse_seconds(field(record, "reload")?)?,
        damage: parse_whole(field(record, "damage")?)?,
        penetration: parse_whole(field(record, "penetration")?)?,
        shell_speed,
        lob: parse_lob(record)?,
    })
}

/// Навесная часть записи `weapon`. Все три параметра это числа или все
/// три `none`: часть навесного оружия ничего не значит.
fn parse_lob(record: &Record) -> Result<Option<LobStats>, String> {
    let blast_field = field(record, "blast_radius")?;
    let scatter_field = field(record, "scatter")?;
    let min_range_field = field(record, "min_range")?;
    match (
        blast_field.value,
        scatter_field.value,
        min_range_field.value,
    ) {
        ("none", "none", "none") => Ok(None),
        ("none", _, _) | (_, "none", _) | (_, _, "none") => Err(format!(
            "line {}: blast_radius, scatter and min_range must be all numbers or all 'none'",
            scatter_field.line_number
        )),
        (_, _, _) => Ok(Some(LobStats {
            blast_radius: Fixed::from_ratio(parse_thousandths(blast_field)?, 1000),
            scatter: Fixed::from_ratio(parse_thousandths(scatter_field)?, 1000),
            min_range: Fixed::from_ratio(parse_thousandths(min_range_field)?, 1000),
        })),
    }
}

/// Запись `wreck`: сколько тиков лежит остов.
fn parse_wreck(record: &Record) -> Result<u32, String> {
    // Пехота остова не оставляет, а у артиллерии срок тот же, что у техники.
    if record.name != "vehicle" {
        return Err(format!(
            "line {}: unknown wreck '{}', expected 'vehicle'",
            record.line_number, record.name
        ));
    }
    check_field_names(record, &["lifetime"])?;
    parse_seconds(field(record, "lifetime")?)
}

/// Запись `stance`: предел погони в единицах мира.
fn parse_chase(record: &Record) -> Result<Fixed, String> {
    check_field_names(record, &["chase"])?;
    let chase = parse_thousandths(field(record, "chase")?)?;
    Ok(Fixed::from_ratio(chase, 1000))
}

/// Запись `unit`. `weapon_names` это имена оружия в порядке номеров.
fn parse_unit(record: &Record, weapon_names: &[&str]) -> Result<UnitStats, String> {
    check_field_names(
        record,
        &[
            "speed",
            "acceleration",
            "turn",
            "turret",
            "weight",
            "weapon",
            "health",
            "armor_front",
            "armor_side",
            "armor_rear",
            "armor_top",
            "module_repair",
            "squad",
        ],
    )?;

    // м/с в единицы за тик: 7.5 это 7500 тысячных, 7500 / 30000 = 1/4.
    // Одно деление в конце: 1/4 получается точно.
    let speed = parse_thousandths(field(record, "speed")?)?;
    let max_speed = Fixed::from_ratio(speed, 1000 * TICKS);

    let acceleration_field = field(record, "acceleration")?;
    let acceleration = if acceleration_field.value == "instant" {
        // Полная скорость с первого тика.
        max_speed
    } else {
        // Делится на тики дважды: прибавка скорости за тик, а сама скорость
        // тоже за тик.
        Fixed::from_ratio(parse_thousandths(acceleration_field)?, 1000 * TICKS * TICKS)
    };

    let turning = parse_turning(field(record, "turn")?)?;
    let turret_field = field(record, "turret")?;
    let turret = if turret_field.value == "none" {
        None
    } else {
        Some(parse_turning(turret_field)?)
    };

    let weight = parse_thousandths(field(record, "weight")?)?;

    let weapon_field = field(record, "weapon")?;
    let weapon = if weapon_field.value == "none" {
        None
    } else {
        match weapon_names
            .iter()
            .position(|name| *name == weapon_field.value)
        {
            Some(number) => Some(WeaponId(
                u32::try_from(number).expect("записей в файле меньше четырёх миллиардов"),
            )),
            None => {
                return Err(format!(
                    "line {}: there is no weapon '{}'",
                    weapon_field.line_number, weapon_field.value
                ));
            }
        }
    };

    let repair_field = field(record, "module_repair")?;
    let module_repair_ticks = if repair_field.value == "none" {
        None
    } else {
        Some(parse_seconds(repair_field)?)
    };

    let squad_field = field(record, "squad")?;
    let squad = if squad_field.value == "none" {
        None
    } else {
        Some(parse_whole(squad_field)?)
    };

    Ok(UnitStats {
        max_speed,
        acceleration,
        turning,
        turret,
        weight: Fixed::from_ratio(weight, 1000),
        weapon,
        max_health: parse_whole(field(record, "health")?)?,
        armor: Armor {
            front: parse_whole(field(record, "armor_front")?)?,
            side: parse_whole(field(record, "armor_side")?)?,
            rear: parse_whole(field(record, "armor_rear")?)?,
            top: parse_whole(field(record, "armor_top")?)?,
        },
        module_repair_ticks,
        squad,
    })
}

/// Скорость поворота корпуса или башни: градусы в секунду или `instant`.
fn parse_turning(field: &Field) -> Result<Turning, String> {
    if field.value == "instant" {
        return Ok(Turning::Instant);
    }
    let speed = parse_thousandths(field)?;
    // Снизу: шаг в тысячные доли градуса утонул бы в округлении.
    // Сверху: дальше быстрее только `instant`.
    if !(5_000..=900_000).contains(&speed) {
        return Err(format!(
            "line {}: {} must be from 5 to 900 degrees per second, or 'instant'",
            field.line_number, field.name
        ));
    }
    Ok(turning_from_speed(speed))
}

/// Ошибка, если в записи есть параметр не из списка: скорее всего
/// это опечатка.
fn check_field_names(record: &Record, known: &[&str]) -> Result<(), String> {
    for field in &record.fields {
        if !known.contains(&field.name) {
            return Err(format!(
                "line {}: unknown parameter '{}', expected one of: {}",
                field.line_number,
                field.name,
                known.join(", ")
            ));
        }
    }
    Ok(())
}

/// Параметр записи по имени.
fn field<'a, 'b>(record: &'b Record<'a>, name: &str) -> Result<&'b Field<'a>, String> {
    match record.fields.iter().find(|field| field.name == name) {
        Some(field) => Ok(field),
        None => Err(format!(
            "line {}: '{}' has no '{name}'",
            record.line_number, record.name
        )),
    }
}

/// Время в секундах, переведённое в тики с округлением вверх: оружие
/// не стреляет чаще, чем написано, и ненулевое время не превращается
/// в ноль тиков.
fn parse_seconds(field: &Field) -> Result<u32, String> {
    let thousandths = parse_thousandths(field)?.unsigned_abs();
    // Наибольшее число файла здесь ещё помещается в `u32`.
    Ok((thousandths * sim::TICKS_PER_SECOND).div_ceil(1000))
}

/// Целое число от нуля: урон, пробитие, здоровье и броня.
fn parse_whole(field: &Field) -> Result<u32, String> {
    match field.value.parse::<u32>() {
        Ok(number) => Ok(number),
        Err(_) => Err(format!(
            "line {}: '{}' is not a whole number from 0 up",
            field.line_number, field.value
        )),
    }
}

/// Десятичное число от нуля в тысячных долях: `7.5` это 7500.
///
/// Через `f64` было бы короче, но дробные числа в мир симуляции не ведут
/// даже через разбор (см. `lib.rs`).
fn parse_thousandths(field: &Field) -> Result<i32, String> {
    let error = || {
        format!(
            "line {}: '{}' is not a number like 7 or 7.5 \
             (up to 3 digits after the point, at most {MAX_NUMBER})",
            field.line_number, field.value
        )
    };

    // Без точки дробной части нет, это то же самое, что «.0».
    let (whole, fraction) = match field.value.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (field.value, "0"),
    };
    // Только цифры: `parse` принял бы ещё и знак «+».
    let only_digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if !only_digits(whole) || !only_digits(fraction) || fraction.len() > 3 {
        return Err(error());
    }

    let whole = match whole.parse::<i32>() {
        Ok(whole) if whole <= MAX_NUMBER => whole,
        Ok(_) | Err(_) => return Err(error()),
    };
    // `{:0<3}` дополняет нулями справа до трёх знаков: «5» это 500 тысячных.
    let fraction = match format!("{fraction:0<3}").parse::<i32>() {
        Ok(fraction) => fraction,
        Err(_) => return Err(error()),
    };
    Ok(whole * 1000 + fraction)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Файл игры. Вставлен при сборке: тест не зависит от текущей папки.
    const GAME_FILE: &str = include_str!("../../../data/game.txt");

    /// Маленький правильный файл. Тесты ошибок портят в нём одну строку.
    const SMALL: &str = "\
weapon gun
range 12.25
reload 0.05
damage 3
shell_speed 120
penetration 7
blast_radius none
scatter none
min_range none
unit infantry
speed 7.5
acceleration instant
turn instant
turret none
weight 1
weapon none
health 40
armor_front 1
armor_side 2
armor_rear 3
armor_top 4
module_repair none
squad 5
unit vehicle
speed 15
acceleration 7.5
turn 90
turret 60
weight 20.5
weapon gun
health 300
armor_front 150
armor_side 80
armor_rear 40
armor_top 30
module_repair 2.01
squad none
wreck vehicle
lifetime 4.01
stance defensive
chase 7.5
stance aggressive
chase 25
unit artillery
speed 6
acceleration 3
turn 45
turret none
weight 20
weapon gun
health 150
armor_front 9
armor_side 9
armor_rear 9
armor_top 9
module_repair 3
squad none
";

    /// Ошибка разбора `SMALL`, в котором `from` заменено на `to`.
    fn error_after(from: &str, to: &str) -> String {
        assert_eq!(SMALL.matches(from).count(), 1, "'{from}' не единственное");
        match parse_game_data(&SMALL.replace(from, to)) {
            Ok(_) => panic!("'{to}' разобралось без ошибки"),
            Err(message) => message,
        }
    }

    #[test]
    fn game_file_is_correct_and_its_vehicle_is_heavier() {
        let data = parse_game_data(GAME_FILE).expect("файл из репозитория правильный");
        // Числа баланса здесь намеренно не проверяются: их меняют.
        assert!(data.vehicle.weight > data.infantry.weight);
        // Пехота это отряд, а машины нет.
        assert!(data.infantry.squad > Some(1));
        assert_eq!(data.vehicle.squad, None);
        assert_eq!(data.artillery.squad, None);
    }

    #[test]
    fn numbers_are_converted_to_ticks() {
        let data = parse_game_data(SMALL).expect("текст правильный");
        assert_eq!(
            data.infantry,
            UnitStats {
                max_speed: Fixed::from_ratio(1, 4),
                acceleration: Fixed::from_ratio(1, 4),
                turning: Turning::Instant,
                turret: None,
                weight: Fixed::ONE,
                weapon: None,
                max_health: 40,
                armor: Armor {
                    front: 1,
                    side: 2,
                    rear: 3,
                    top: 4,
                },
                module_repair_ticks: None,
                squad: Some(5),
            }
        );
        assert_eq!(data.vehicle.max_speed, Fixed::from_ratio(1, 2));
        assert_eq!(data.vehicle.acceleration, Fixed::from_ratio(1, 120));
        assert_eq!(data.vehicle.turret, Some(turning_from_speed(60_000)));
        assert_eq!(data.vehicle.weight, Fixed::from_ratio(41, 2));
        assert_eq!(data.vehicle.weapon, Some(WeaponId(0)));
        assert_eq!(data.vehicle.max_health, 300);
        // 2,01 с это 60,3 тика, вверх до 61.
        assert_eq!(data.vehicle.module_repair_ticks, Some(61));
        assert_eq!(data.vehicle.squad, None);
        assert_eq!(
            data.vehicle.armor,
            Armor {
                front: 150,
                side: 80,
                rear: 40,
                top: 30,
            }
        );
        assert_eq!(data.artillery.max_health, 150);
        assert_eq!(data.artillery.turret, None);
        assert_eq!(data.artillery.turning, turning_from_speed(45_000));
        assert_eq!(
            data.weapons,
            vec![WeaponStats {
                range: Fixed::from_ratio(49, 4),
                // 0,05 с это полтора тика, вверх до двух.
                reload_ticks: 2,
                damage: 3,
                penetration: 7,
                shell_speed: Some(Fixed::from_int(4)),
                lob: None,
            }]
        );
        // 4,01 с это 120,3 тика, вверх до 121.
        assert_eq!(data.wreck_ticks, 121);
        assert_eq!(data.defensive_chase, Fixed::from_ratio(15, 2));
        assert_eq!(data.aggressive_chase, Fixed::from_int(25));
    }

    #[test]
    fn instant_weapon_has_no_shell() {
        let text = SMALL.replace("shell_speed 120", "shell_speed instant");
        let data = parse_game_data(&text).expect("текст правильный");
        assert_eq!(data.weapons[0].shell_speed, None);
    }

    #[test]
    fn lobbing_weapon_has_a_blast_and_a_scatter() {
        let text = SMALL
            .replace("blast_radius none", "blast_radius 5.5")
            .replace("scatter none", "scatter 0")
            .replace("min_range none", "min_range 2.5");
        let data = parse_game_data(&text).expect("текст правильный");
        let lob = LobStats {
            blast_radius: Fixed::from_ratio(11, 2),
            scatter: Fixed::ZERO,
            min_range: Fixed::from_ratio(5, 2),
        };
        assert_eq!(data.weapons[0].lob, Some(lob));

        let far = text.replace("min_range 2.5", "min_range far");
        let message = parse_game_data(&far).expect_err("не число");
        assert!(message.starts_with("line 9: 'far' is not"), "{message}");

        // Навесом стреляют только снарядом.
        let text = text.replace("shell_speed 120", "shell_speed instant");
        let message = parse_game_data(&text).expect_err("снаряда нет");
        assert!(message.contains("blast_radius needs a shell"), "{message}");
    }

    #[test]
    fn instant_turret_is_a_turret() {
        let text = SMALL.replace("turret 60", "turret instant");
        let data = parse_game_data(&text).expect("текст правильный");
        assert_eq!(data.vehicle.turret, Some(Turning::Instant));
    }

    #[test]
    fn order_comments_and_line_endings_do_not_matter() {
        // Записи юнитов раньше оружия, комментарии, строки как в Windows.
        let units_start = SMALL.find("unit infantry").expect("запись есть");
        let (weapon, units) = SMALL.split_at(units_start);
        let text = format!("# начало\n\n{units}{weapon}").replace('\n', "  # слово\r\n");
        assert_eq!(parse_game_data(&text), parse_game_data(SMALL));
    }

    #[test]
    fn errors_name_the_line_and_the_reason() {
        let cases = [
            (
                "blast_radius none",
                "blast_radius 5",
                "line 8: blast_radius, scatter and min_range must be all",
            ),
            (
                "scatter none",
                "scatter 5",
                "line 8: blast_radius, scatter and min_range must be all",
            ),
            ("scatter none\n", "", "line 1: 'gun' has no 'scatter'"),
            (
                "min_range none",
                "min_range 5",
                "line 8: blast_radius, scatter and min_range must be all",
            ),
            ("min_range none\n", "", "line 1: 'gun' has no 'min_range'"),
            (
                "min_range none",
                "min_range near",
                "line 8: blast_radius, scatter and min_range must be all",
            ),
            (
                "armor_top 30\n",
                "",
                "line 24: 'vehicle' has no 'armor_top'",
            ),
            ("speed 15", "speed fast", "line 25: 'fast' is not a number"),
            ("speed 15", "speed -15", "line 25: '-15' is not a number"),
            ("speed 15", "speed +15", "line 25: '+15' is not a number"),
            ("speed 15", "speed 1.2345", "line 25: '1.2345' is not"),
            ("speed 15", "speed 15.", "line 25: '15.' is not a number"),
            ("speed 15", "speed 100001", "line 25: '100001' is not"),
            ("speed 15", "speed", "line 25: expected two words"),
            ("speed 15", "speed 15 m", "line 25: expected two words"),
            ("speed 15", "sped 15", "line 25: unknown parameter 'sped'"),
            ("speed 15\n", "", "line 24: 'vehicle' has no 'speed'"),
            ("turn 90", "speed 9", "line 27: 'speed' is given twice"),
            ("turn 90", "turn 1", "line 27: turn must be from 5 to 900"),
            ("turn 90", "turn 901", "line 27: turn must be from 5 to 900"),
            (
                "turret 60",
                "turret 4",
                "line 28: turret must be from 5 to 900",
            ),
            ("turret 60", "turret no", "line 28: 'no' is not a number"),
            ("turret 60\n", "", "line 24: 'vehicle' has no 'turret'"),
            ("damage 3", "damage 3.5", "line 4: '3.5' is not a whole"),
            ("health 300", "health 3.5", "line 31: '3.5' is not a whole"),
            ("health 300\n", "", "line 24: 'vehicle' has no 'health'"),
            ("health 300", "health 0", "unit vehicle: health must be"),
            (
                "armor_front 150",
                "armor_front thick",
                "line 32: 'thick' is not a whole",
            ),
            ("armor_side 80", "armor_side 8.5", "line 33: '8.5' is not"),
            (
                "armor_rear 40\n",
                "",
                "line 24: 'vehicle' has no 'armor_rear'",
            ),
            (
                "armor_rear 40",
                "armor_roof 40",
                "line 34: unknown parameter 'armor_roof'",
            ),
            (
                "module_repair 2.01",
                "module_repair soon",
                "line 36: 'soon' is not a number",
            ),
            (
                "module_repair 2.01\n",
                "",
                "line 24: 'vehicle' has no 'module_repair'",
            ),
            (
                "module_repair 2.01",
                "module_repair 0",
                "unit vehicle: module_repair must be",
            ),
            ("squad 5", "squad many", "line 23: 'many' is not a whole"),
            ("squad 5", "squad 2.5", "line 23: '2.5' is not a whole"),
            ("squad 5\n", "", "line 10: 'infantry' has no 'squad'"),
            ("squad 5", "squad 0", "unit infantry: squad must be from 1"),
            (
                "squad 5",
                "squad 3",
                "unit infantry: health 40 cannot be split",
            ),
            (
                "penetration 7",
                "penetration x",
                "line 6: 'x' is not a whole",
            ),
            ("penetration 7\n", "", "line 1: 'gun' has no 'penetration'"),
            (
                "weapon none",
                "weapon bow",
                "line 16: there is no weapon 'bow'",
            ),
            ("weapon none\n", "", "line 10: 'infantry' has no 'weapon'"),
            (
                "unit vehicle",
                "unit tank",
                "line 24: unknown unit kind 'tank'",
            ),
            (
                "unit vehicle",
                "unit infantry",
                "line 24: 'infantry' is described twice, first on line 10",
            ),
            (
                "weapon gun\nrange",
                "weapon none\nrange",
                "line 1: a weapon cannot be named 'none'",
            ),
            (
                "weapon gun\nrange",
                "speed 1\nrange",
                "line 1: 'speed' stands before the first",
            ),
            (
                "shell_speed 120",
                "shell_speed fast",
                "line 5: 'fast' is not a number",
            ),
            (
                "shell_speed 120\n",
                "",
                "line 1: 'gun' has no 'shell_speed'",
            ),
            (
                "shell_speed 120",
                "shell_speed 20",
                "weapon 0: shell_speed must be from 30 to 300",
            ),
            (
                "lifetime 4.01",
                "lifetime x",
                "line 39: 'x' is not a number",
            ),
            (
                "lifetime 4.01\n",
                "",
                "line 38: 'vehicle' has no 'lifetime'",
            ),
            (
                "lifetime 4.01",
                "life 4",
                "line 39: unknown parameter 'life'",
            ),
            (
                "wreck vehicle",
                "wreck infantry",
                "line 38: unknown wreck 'infantry'",
            ),
            (
                "wreck vehicle\nlifetime 4.01\n",
                "",
                "there is no 'wreck vehicle' record",
            ),
            (
                "lifetime 4.01",
                "lifetime 100001",
                "line 39: '100001' is not",
            ),
            ("chase 7.5", "chase far", "line 41: 'far' is not a number"),
            ("chase 7.5\n", "", "line 40: 'defensive' has no 'chase'"),
            ("chase 7.5", "run 7", "line 41: unknown parameter 'run'"),
            (
                "stance aggressive",
                "stance hold_fire",
                "line 42: unknown stance 'hold_fire'",
            ),
            (
                "stance aggressive",
                "stance defensive",
                "line 42: 'defensive' is described twice, first on line 40",
            ),
            (
                "stance defensive\nchase 7.5\n",
                "",
                "there is no 'stance defensive' record",
            ),
            (
                "stance aggressive\nchase 25\n",
                "",
                "there is no 'stance aggressive' record",
            ),
            // Границы проверяет симуляция, номера строки у неё нет.
            ("chase 25", "chase 100.001", "stance aggressive: chase must"),
            (
                "lifetime 4.01",
                "lifetime 0",
                "wreck vehicle: lifetime must be",
            ),
            ("speed 15", "speed 31", "unit vehicle: speed must be"),
            ("weight 20.5", "weight 0", "unit vehicle: weight must be"),
            (
                "reload 0.05",
                "reload 0",
                "weapon 0: reload must be above 0",
            ),
        ];
        for (from, to, expected) in cases {
            let message = error_after(from, to);
            assert!(message.starts_with(expected), "{to:?}: {message}");
        }
    }

    #[test]
    fn all_unit_kinds_are_required() {
        let vehicle_start = SMALL.find("unit vehicle").expect("запись есть");
        assert_eq!(
            parse_game_data(&SMALL[..vehicle_start]),
            Err("there is no 'unit vehicle' record".to_string())
        );
        let artillery_start = SMALL.find("unit artillery").expect("запись есть");
        assert_eq!(
            parse_game_data(&SMALL[..artillery_start]),
            Err("there is no 'unit artillery' record".to_string())
        );
        assert_eq!(
            parse_game_data(""),
            Err("there is no 'unit infantry' record".to_string())
        );
    }
}
