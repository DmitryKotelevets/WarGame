//! Карта: сетка клеток с проходимостью и высотой.
//!
//! Карта это прямоугольник из квадратных клеток. У каждой клетки три
//! свойства: можно ли по ней ходить, что на ней стоит (`CellObject`)
//! и какой высоты на ней земля. На сетке стоят поиск пути и линия огня,
//! будут стоять укрытия, строительство и туман войны (решение № 8
//! в docs/decisions.md).
//!
//! Проходимость и объект записаны отдельно, хотя низкая стенка всегда
//! непроходима. Причина в остове (`wreck.rs`): он закрывает клетку
//! и потом открывает её, а кусты под ним должны остаться кустами.
//!
//! Угол клетки (0, 0) лежит в начале координат мира, карта занимает
//! положительные x и y. Точка с отрицательной координатой всегда вне
//! карты. Ось y, как и в мире, идёт от камеры: клетки с большим y дальше.
//!
//! Высота здесь называется `elevation`, чтобы не путать её с размером
//! прямоугольника по вертикали (`size_y`).
//!
//! Карта лежит в `World::map` и входит в хеш мира. Текст файла карты
//! разбирает `map_text.rs`.

use crate::fixed::Fixed;
use crate::hash::StateHasher;
use crate::vec2::Vec2Fixed;

/// Сторона клетки в единицах мира (метрах). Куб юнита тоже 2 м: юнит
/// занимает одну клетку, и поиску пути не нужно учитывать его ширину.
pub const CELL_SIZE: i32 = 2;

/// Наибольший размер карты по одной стороне, в клетках. Защищает
/// от опечатки в файле, после которой память ушла бы на миллиарды клеток.
pub const MAX_MAP_SIZE: u32 = 1024;

/// Номер клетки: столбец `x` и ряд `y`, оба от нуля. Отдельный тип,
/// чтобы клетку нельзя было спутать с точкой мира.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CellCoord {
    pub x: u32,
    pub y: u32,
}

/// Что стоит на клетке и отличает её от голой земли и от высокой стены.
///
/// Высокая стена сюда не входит: это просто непроходимая клетка без
/// объекта.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CellObject {
    /// Ничего: голая земля или высокая стена.
    None,
    /// Стенка по пояс: пройти нельзя, стрелять поверх можно.
    LowWall,
    /// Кусты: можно и ходить, и стрелять.
    Bushes,
}

/// Карта. Поля закрыты: длина всех списков обязана равняться
/// `size_x * size_y`, и снаружи это правило нарушить нельзя.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Map {
    size_x: u32,
    size_y: u32,
    /// Проходимость клеток, ряд за рядом: сначала весь ряд `y == 0`,
    /// потом `y == 1` и так далее. Номер клетки в списке считает `index`.
    passable: Vec<bool>,
    /// Что стоит на клетках, в том же порядке.
    objects: Vec<CellObject>,
    /// Высота земли в клетках, в том же порядке.
    elevation: Vec<Fixed>,
}

impl Map {
    /// Ровная карта без препятствий: всё проходимо, высота 0.
    ///
    /// Размер 0 или больше `MAX_MAP_SIZE` это паника: карты без клеток
    /// не бывает, а огромная почти наверняка ошибка.
    pub fn new(size_x: u32, size_y: u32) -> Map {
        if size_x == 0 || size_y == 0 {
            panic!("Map::new: map size must not be zero (got {size_x} x {size_y})");
        }
        if size_x > MAX_MAP_SIZE || size_y > MAX_MAP_SIZE {
            panic!("Map::new: map size must not exceed {MAX_MAP_SIZE} (got {size_x} x {size_y})");
        }
        let cell_count = to_usize(size_x) * to_usize(size_y);
        Map {
            size_x,
            size_y,
            passable: vec![true; cell_count],
            objects: vec![CellObject::None; cell_count],
            elevation: vec![Fixed::ZERO; cell_count],
        }
    }

    /// Число клеток по оси x.
    pub fn size_x(&self) -> u32 {
        self.size_x
    }

    /// Число клеток по оси y.
    pub fn size_y(&self) -> u32 {
        self.size_y
    }

    /// Лежит ли клетка внутри карты.
    pub fn contains(&self, cell: CellCoord) -> bool {
        cell.x < self.size_x && cell.y < self.size_y
    }

    /// Можно ли ходить по клетке. Клетка вне карты это паника: вызывающий
    /// сначала спрашивает `contains`. То же у методов ниже.
    pub fn is_passable(&self, cell: CellCoord) -> bool {
        self.passable[self.index(cell)]
    }

    /// Что стоит на клетке.
    pub fn object(&self, cell: CellCoord) -> CellObject {
        self.objects[self.index(cell)]
    }

    /// Открыта ли клетка для прямого выстрела. Закрывают его высокая стена
    /// и остов, а стенка по пояс нет: снаряд летит выше неё.
    pub fn is_open_to_fire(&self, cell: CellCoord) -> bool {
        // Проходимость первой: почти все клетки на линии проходимы,
        // и второй список читать не приходится.
        self.is_passable(cell) || self.object(cell) == CellObject::LowWall
    }

    /// Высота земли в клетке.
    pub fn elevation(&self, cell: CellCoord) -> Fixed {
        self.elevation[self.index(cell)]
    }

    pub fn set_passable(&mut self, cell: CellCoord, passable: bool) {
        let index = self.index(cell);
        self.passable[index] = passable;
    }

    /// Ставит на клетку объект и делает её такой проходимой, какой он
    /// требует.
    pub fn set_object(&mut self, cell: CellCoord, object: CellObject) {
        let index = self.index(cell);
        self.objects[index] = object;
        self.passable[index] = match object {
            CellObject::None | CellObject::Bushes => true,
            CellObject::LowWall => false,
        };
    }

    pub fn set_elevation(&mut self, cell: CellCoord, elevation: Fixed) {
        let index = self.index(cell);
        self.elevation[index] = elevation;
    }

    /// Клетка, в которой лежит точка мира, или `None`, если точка вне
    /// карты.
    ///
    /// Клетке принадлежат её левая и нижняя границы: точка ровно на линии
    /// между двумя клетками относится к правой (или верхней) из них.
    /// Поэтому точка на правом или верхнем краю карты уже снаружи.
    pub fn cell_at(&self, point: Vec2Fixed) -> Option<CellCoord> {
        let x = cell_number(point.x);
        let y = cell_number(point.y);
        // Отрицательный номер в `u32` не превращается: точка левее
        // или ниже карты.
        let x = u32::try_from(x).ok()?;
        let y = u32::try_from(y).ok()?;
        let cell = CellCoord { x, y };
        if self.contains(cell) {
            Some(cell)
        } else {
            None
        }
    }

    /// Точка мира в центре клетки. Клетка вне карты это паника.
    pub fn cell_center(&self, cell: CellCoord) -> Vec2Fixed {
        if !self.contains(cell) {
            self.panic_outside(cell);
        }
        Vec2Fixed::new(center_coordinate(cell.x), center_coordinate(cell.y))
    }

    /// Записывает карту в хеш мира: размеры, потом клетки в порядке
    /// хранения, у каждой проходимость с объектом и высота. Порядок это
    /// часть формата хеша (см. `World::hash`).
    ///
    /// Карта входит в хеш целиком: два мира с разными картами это разные
    /// миры. Остовы (`wreck.rs`) меняют клетки во время игры, а в вехе 10
    /// к ним добавятся постройки.
    pub fn hash_into(&self, hasher: &mut StateHasher) {
        // Разбор на поля целиком: новое поле карты без строки здесь
        // не скомпилируется.
        let Map {
            size_x,
            size_y,
            passable,
            objects,
            elevation,
        } = self;

        hasher.write_u32(*size_x);
        hasher.write_u32(*size_y);
        // Проходимость и объект пишутся одним байтом. У клетки без объекта
        // это 0 или 1, как до появления объектов: хеши старых карт
        // не изменились.
        for index in 0..passable.len() {
            let object_code = match objects[index] {
                CellObject::None => 0,
                CellObject::LowWall => 2,
                CellObject::Bushes => 4,
            };
            hasher.write_u8(u8::from(passable[index]) + object_code);
            hasher.write_i64(elevation[index].raw());
        }
    }

    /// Проверяет правила, верные для любой исправной карты. Нарушение
    /// это паника с названием правила (см. `invariants.rs`).
    pub fn check_invariants(&self) {
        if self.size_x == 0 || self.size_y == 0 {
            panic!("invariant violated: map size is zero");
        }
        if self.size_x > MAX_MAP_SIZE || self.size_y > MAX_MAP_SIZE {
            panic!("invariant violated: map size exceeds the limit");
        }
        let cell_count = to_usize(self.size_x) * to_usize(self.size_y);
        if self.passable.len() != cell_count {
            panic!("invariant violated: passability list length differs from the cell count");
        }
        if self.objects.len() != cell_count {
            panic!("invariant violated: object list length differs from the cell count");
        }
        if self.elevation.len() != cell_count {
            panic!("invariant violated: elevation list length differs from the cell count");
        }
        for (object, passable) in self.objects.iter().zip(&self.passable) {
            if *object == CellObject::LowWall && *passable {
                panic!("invariant violated: passable low wall");
            }
        }
    }

    /// Номер клетки в списках `passable` и `elevation`.
    fn index(&self, cell: CellCoord) -> usize {
        // Без этой проверки клетка с `x` за правым краем тихо попала бы
        // в следующий ряд: номер в списке у неё был бы допустимым.
        if !self.contains(cell) {
            self.panic_outside(cell);
        }
        to_usize(cell.y) * to_usize(self.size_x) + to_usize(cell.x)
    }

    /// Паника с понятным текстом. `-> !` значит, что функция не
    /// возвращается.
    fn panic_outside(&self, cell: CellCoord) -> ! {
        panic!(
            "Map: cell ({}, {}) is outside the map of size {} x {}",
            cell.x, cell.y, self.size_x, self.size_y
        );
    }
}

/// Номер клетки вдоль одной оси для координаты мира. Может быть
/// отрицательным или больше размера карты: это проверяет `cell_at`.
fn cell_number(coordinate: Fixed) -> i64 {
    // Сначала округляем координату вниз до целого, потом делим на размер
    // клетки тоже с округлением вниз (`div_euclid`; обычное `/` округляет
    // к нулю и дало бы для −1 клетку 0 вместо −1). Результат тот же, что
    // у деления дробного числа, но без деления `Fixed`.
    coordinate.floor_to_int().div_euclid(i64::from(CELL_SIZE))
}

/// Координата центра клетки с номером `number` вдоль одной оси.
fn center_coordinate(number: u32) -> Fixed {
    // Номер не больше `MAX_MAP_SIZE`, поэтому произведение помещается
    // в `i32` с большим запасом.
    let number = match i32::try_from(number) {
        Ok(number) => number,
        Err(_) => panic!("Map: cell number {number} does not fit in i32"),
    };
    let near_edge = Fixed::from_int(number * CELL_SIZE);
    let half_cell = Fixed::from_ratio(CELL_SIZE, 2);
    near_edge + half_cell
}

/// `u32` как `usize` для номеров в списке. На всех наших платформах
/// `usize` не уже 32 бит, поэтому `as` здесь ничего не обрезает.
fn to_usize(value: u32) -> usize {
    value as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn cell(x: u32, y: u32) -> CellCoord {
        CellCoord { x, y }
    }

    /// Точка мира из двух `raw`: для точек рядом с границами клеток.
    fn point_raw(x: i64, y: i64) -> Vec2Fixed {
        Vec2Fixed::new(Fixed::from_raw(x), Fixed::from_raw(y))
    }

    #[test]
    fn new_map_is_flat_and_passable() {
        let map = Map::new(4, 3);
        assert_eq!(map.size_x(), 4);
        assert_eq!(map.size_y(), 3);
        for y in 0..3 {
            for x in 0..4 {
                assert!(map.is_passable(cell(x, y)));
                assert_eq!(map.elevation(cell(x, y)), Fixed::ZERO);
            }
        }
    }

    #[test]
    fn largest_allowed_map_can_be_created() {
        let map = Map::new(MAX_MAP_SIZE, 1);
        let last = cell(MAX_MAP_SIZE - 1, 0);
        assert!(map.contains(last));
        // Центр самой дальней клетки считается без переполнения.
        assert_eq!(map.cell_at(map.cell_center(last)), Some(last));
    }

    #[test]
    #[should_panic(expected = "map size must not be zero")]
    fn zero_width_panics() {
        Map::new(0, 3);
    }

    #[test]
    #[should_panic(expected = "map size must not be zero")]
    fn zero_height_panics() {
        Map::new(3, 0);
    }

    #[test]
    #[should_panic(expected = "map size must not exceed 1024")]
    fn too_large_map_panics() {
        Map::new(4, 1025);
    }

    #[test]
    fn set_passable_changes_exactly_one_cell() {
        let mut map = Map::new(4, 3);
        map.set_passable(cell(2, 1), false);
        for y in 0..3 {
            for x in 0..4 {
                let expected = !(x == 2 && y == 1);
                assert_eq!(map.is_passable(cell(x, y)), expected, "клетка ({x}, {y})");
            }
        }
        // Обратно тоже работает.
        map.set_passable(cell(2, 1), true);
        assert_eq!(map, Map::new(4, 3));
    }

    #[test]
    fn set_elevation_changes_exactly_one_cell() {
        let mut map = Map::new(4, 3);
        let hill = Fixed::from_ratio(3, 2);
        map.set_elevation(cell(3, 2), hill);
        for y in 0..3 {
            for x in 0..4 {
                let expected = if x == 3 && y == 2 { hill } else { Fixed::ZERO };
                assert_eq!(map.elevation(cell(x, y)), expected, "клетка ({x}, {y})");
            }
        }
        // Проходимость высота не трогает.
        assert!(map.is_passable(cell(3, 2)));
    }

    #[test]
    fn contains_knows_the_edges() {
        let map = Map::new(4, 3);
        assert!(map.contains(cell(0, 0)));
        assert!(map.contains(cell(3, 0)));
        assert!(map.contains(cell(0, 2)));
        assert!(map.contains(cell(3, 2)));
        assert!(!map.contains(cell(4, 0)));
        assert!(!map.contains(cell(0, 3)));
        assert!(!map.contains(cell(4, 3)));
    }

    #[test]
    #[should_panic(expected = "cell (4, 0) is outside the map of size 4 x 3")]
    fn is_passable_outside_the_map_panics() {
        // Без проверки эта клетка прочиталась бы как (0, 1).
        Map::new(4, 3).is_passable(cell(4, 0));
    }

    #[test]
    #[should_panic(expected = "cell (0, 3) is outside the map of size 4 x 3")]
    fn set_elevation_outside_the_map_panics() {
        Map::new(4, 3).set_elevation(cell(0, 3), Fixed::ONE);
    }

    #[test]
    #[should_panic(expected = "cell (9, 9) is outside the map of size 4 x 3")]
    fn cell_center_outside_the_map_panics() {
        Map::new(4, 3).cell_center(cell(9, 9));
    }

    #[test]
    fn cell_at_finds_the_cell_under_a_point() {
        let map = Map::new(4, 3);
        assert_eq!(map.cell_at(Vec2Fixed::ZERO), Some(cell(0, 0)));
        assert_eq!(map.cell_at(Vec2Fixed::from_ints(1, 1)), Some(cell(0, 0)));
        assert_eq!(map.cell_at(Vec2Fixed::from_ints(5, 3)), Some(cell(2, 1)));
        assert_eq!(map.cell_at(Vec2Fixed::from_ints(7, 5)), Some(cell(3, 2)));
    }

    #[test]
    fn point_on_a_border_belongs_to_the_further_cell() {
        let map = Map::new(4, 3);
        // Граница между клетками 0 и 1 проходит по координате 2.
        let border = Fixed::from_int(CELL_SIZE).raw();
        assert_eq!(map.cell_at(point_raw(border - 1, 0)), Some(cell(0, 0)));
        assert_eq!(map.cell_at(point_raw(border, 0)), Some(cell(1, 0)));
        assert_eq!(map.cell_at(point_raw(0, border - 1)), Some(cell(0, 0)));
        assert_eq!(map.cell_at(point_raw(0, border)), Some(cell(0, 1)));
    }

    #[test]
    fn points_outside_the_map_have_no_cell() {
        let map = Map::new(4, 3);
        // Карта занимает x от 0 до 8 и y от 0 до 6.
        assert_eq!(map.cell_at(Vec2Fixed::from_ints(-1, 1)), None);
        assert_eq!(map.cell_at(Vec2Fixed::from_ints(1, -1)), None);
        // Самый маленький шаг левее нуля уже снаружи.
        assert_eq!(map.cell_at(point_raw(-1, 0)), None);
        assert_eq!(map.cell_at(point_raw(0, -1)), None);
        // Правый и верхний край карте не принадлежат.
        assert_eq!(map.cell_at(Vec2Fixed::from_ints(8, 1)), None);
        assert_eq!(map.cell_at(Vec2Fixed::from_ints(1, 6)), None);
        // Последняя точка перед краем ещё внутри.
        let right_edge = Fixed::from_int(8).raw();
        assert_eq!(map.cell_at(point_raw(right_edge - 1, 0)), Some(cell(3, 0)));
        assert_eq!(map.cell_at(Vec2Fixed::from_ints(1000, 1000)), None);
    }

    #[test]
    fn cell_center_is_in_the_middle_of_the_cell() {
        let map = Map::new(4, 3);
        assert_eq!(map.cell_center(cell(0, 0)), Vec2Fixed::from_ints(1, 1));
        assert_eq!(map.cell_center(cell(3, 2)), Vec2Fixed::from_ints(7, 5));
    }

    /// Хеш одной карты.
    fn hash_of(map: &Map) -> u64 {
        let mut hasher = StateHasher::new();
        map.hash_into(&mut hasher);
        hasher.finish().raw()
    }

    #[test]
    fn hash_of_the_smallest_map_is_written_field_by_field() {
        // Карта 1 на 1: размеры, потом одна клетка (проходима, высота 0).
        let mut by_hand = StateHasher::new();
        by_hand.write_u32(1);
        by_hand.write_u32(1);
        by_hand.write_bool(true);
        by_hand.write_i64(0);
        assert_eq!(hash_of(&Map::new(1, 1)), by_hand.finish().raw());
    }

    #[test]
    fn hash_depends_on_the_size() {
        let hashes = [
            hash_of(&Map::new(8, 8)),
            hash_of(&Map::new(8, 9)),
            hash_of(&Map::new(9, 8)),
        ];
        assert_ne!(hashes[0], hashes[1]);
        assert_ne!(hashes[0], hashes[2]);
        assert_ne!(hashes[1], hashes[2]);
        // Клеток поровну, но форма разная.
        assert_ne!(hash_of(&Map::new(2, 3)), hash_of(&Map::new(3, 2)));
    }

    #[test]
    fn hash_depends_on_passability_and_its_place() {
        let flat = Map::new(4, 3);
        let mut first = Map::new(4, 3);
        first.set_passable(cell(1, 2), false);
        let mut second = Map::new(4, 3);
        second.set_passable(cell(2, 1), false);

        assert_ne!(hash_of(&first), hash_of(&flat));
        assert_ne!(hash_of(&second), hash_of(&flat));
        assert_ne!(hash_of(&first), hash_of(&second));
    }

    #[test]
    fn hash_depends_on_elevation() {
        let flat = Map::new(4, 3);
        let mut hill = Map::new(4, 3);
        hill.set_elevation(cell(3, 0), Fixed::ONE);
        assert_ne!(hash_of(&hill), hash_of(&flat));

        // Сдвиг на самый маленький шаг сетки тоже виден.
        let mut bump = Map::new(4, 3);
        bump.set_elevation(cell(3, 0), Fixed::from_raw(1));
        assert_ne!(hash_of(&bump), hash_of(&flat));
        assert_ne!(hash_of(&bump), hash_of(&hill));
    }

    #[test]
    fn healthy_maps_pass_the_invariant_check() {
        Map::new(1, 1).check_invariants();
        Map::new(MAX_MAP_SIZE, 3).check_invariants();

        let mut map = Map::new(4, 3);
        map.set_passable(cell(1, 1), false);
        map.set_elevation(cell(2, 2), Fixed::ONE);
        map.check_invariants();
    }

    #[test]
    #[should_panic(expected = "invariant violated: passability list length differs")]
    fn short_passability_list_is_caught() {
        let mut map = Map::new(4, 3);
        map.passable.pop();
        map.check_invariants();
    }

    #[test]
    #[should_panic(expected = "invariant violated: object list length differs")]
    fn short_object_list_is_caught() {
        let mut map = Map::new(4, 3);
        map.objects.pop();
        map.check_invariants();
    }

    #[test]
    #[should_panic(expected = "invariant violated: elevation list length differs")]
    fn long_elevation_list_is_caught() {
        let mut map = Map::new(4, 3);
        map.elevation.push(Fixed::ZERO);
        map.check_invariants();
    }

    #[test]
    #[should_panic(expected = "invariant violated: map size is zero")]
    fn zero_size_is_caught() {
        let mut map = Map::new(4, 3);
        map.size_y = 0;
        map.check_invariants();
    }

    #[test]
    #[should_panic(expected = "invariant violated: map size exceeds the limit")]
    fn too_large_size_is_caught() {
        let mut map = Map::new(4, 3);
        map.size_x = MAX_MAP_SIZE + 1;
        map.check_invariants();
    }

    proptest! {
        /// Центр клетки лежит в этой же клетке, для любой клетки карты.
        #[test]
        fn center_of_a_cell_is_inside_it(
            // Небольшие карты: на каждую проверку создаётся новая, а карта
            // наибольшего размера это миллион клеток.
            size_x in 1u32..=64,
            size_y in 1u32..=64,
            pick_x in any::<u32>(),
            pick_y in any::<u32>(),
        ) {
            let map = Map::new(size_x, size_y);
            let picked = cell(pick_x % size_x, pick_y % size_y);
            prop_assert_eq!(map.cell_at(map.cell_center(picked)), Some(picked));
        }
    }
}
