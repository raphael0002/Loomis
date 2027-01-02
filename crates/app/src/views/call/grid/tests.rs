use super::*;

const PAGE: (f32, f32) = (1_100., 650.);

#[test]
fn few_and_many_people_get_the_shape_of_the_plan() {
    let shape = |people| {
        let grid = Grid::new(people, PAGE.0, PAGE.1);
        (grid.columns, grid.rows)
    };
    assert_eq!(shape(1), (1, 1));
    assert_eq!(shape(2), (2, 1));
    assert_eq!((shape(3), shape(4)), ((2, 2), (2, 2)));
    assert_eq!((shape(5), shape(6)), ((3, 2), (3, 2)));
    assert_eq!((shape(7), shape(9)), ((3, 3), (3, 3)));
    assert_eq!((shape(10), shape(16)), ((4, 3), (4, 4)));
    assert_eq!((shape(17), shape(25)), ((5, 4), (5, 5)));
    assert_eq!(Grid::new(4, 420., 800.).columns, 1, "a narrow window");
    assert_eq!(Grid::new(0, PAGE.0, PAGE.1), Grid::new(1, PAGE.0, PAGE.1));
}

#[test]
fn tiles_never_overlap_nor_leave_the_room_and_none_could_be_larger() {
    for people in 1..=25 {
        for step in 0..200_u16 {
            let (width, height) = (
                f32::from(280 + step * 13 % 2_300),
                f32::from(180 + step * 29 % 1_300),
            );
            let grid = Grid::new(people, width, height);
            let (w, h) = grid.tile;
            assert!(w >= LEAST.0 && h >= LEAST.1, "{people} in {width}x{height}");
            assert!(w / h <= WIDEST + 0.01 && h <= w + 0.01, "{grid:?}");
            let scrolls = grid.height() > height + 0.01;
            let places: Vec<_> = (0..people)
                .map(|index| grid.place(index, people, width, height))
                .collect();
            for (index, &(x, y)) in places.iter().enumerate() {
                assert!(x >= -0.01 && x + w <= width + 0.01, "{grid:?} {width}");
                assert!(y >= 0. && (scrolls || y + h <= height + 0.01), "{grid:?}");
                for &(other_x, other_y) in &places[..index] {
                    let apart = (x - other_x).abs() >= w || (y - other_y).abs() >= h;
                    assert!(apart, "{people} in {width}x{height}");
                }
            }
            for columns in 1..=people {
                let other = Grid::whole(people, columns, width, height);
                let useful = other.tile.0 >= LEAST.0 && other.tile.1 >= LEAST.1;
                assert!(!useful || !scrolls && other.area() <= grid.area() + 0.01);
            }
        }
    }
}

#[test]
fn a_last_row_that_is_not_full_stands_in_the_middle() {
    let grid = Grid::new(3, PAGE.0, PAGE.1);
    let (x, _) = grid.place(2, 3, PAGE.0, PAGE.1);
    assert!((x + grid.tile.0 / 2. - PAGE.0 / 2.).abs() < 0.01);
}
