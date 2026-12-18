//! What happens to the cells of a table: merging, splitting, filtering and sorting. No drawing here.

use super::*;

/// The width of a cell over `span` columns from `from`.
pub(super) fn span_width(col_ws: &[f32], from: usize, span: usize) -> f32 {
    col_ws[from..(from + span).min(col_ws.len())].iter().sum()
}

/// Merge the cells `c0..=c1` of a row into the first one, whose text takes the others' text.
pub(super) fn merge_cells(cells: &mut [Vec<String>], r: usize, c0: usize, c1: usize) {
    // cells merged downwards stay as they are: a merge over them would tangle the two
    let tied = |row: usize, c: usize| cells.get(row).and_then(|x| x.get(c)).is_some_and(|t| inline::is_under(t));
    if (c0..=c1).any(|c| tied(r, c) || tied(r + 1, c)) {
        return;
    }
    // a merge already reaching into the range is undone first
    for c in 0..cells[r].len() {
        let n = inline::span_of(&cells[r][c]);
        if n > 1 && c <= c1 && c + n > c0 {
            split_cell(cells, r, c);
        }
    }
    let mut text = inline::split_fill(&cells[r][c0]).1.trim().to_string();
    for cell in cells[r].iter_mut().take(c1 + 1).skip(c0 + 1) {
        let other = inline::split_fill(cell).1.trim().to_string();
        if !other.is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&other);
        }
        *cell = inline::set_span("", 0);
    }
    let fill = inline::split_fill(&cells[r][c0]).0.map(str::to_string);
    cells[r][c0] = inline::set_span(&inline::set_fill(&text, fill.as_deref()), c1 - c0 + 1);
}

/// Merge the cells `r0..=r1` of a column into the first one, whose text takes the others' text.
/// Cells already merged sideways are left alone (nothing happens).
pub(super) fn merge_down(cells: &mut [Vec<String>], c: usize, r0: usize, r1: usize) {
    if r1 >= cells.len() || r0 >= r1 || (r0..=r1).any(|r| cells[r].get(c).is_none_or(|t| inline::span_of(t) != 1)) {
        return;
    }
    for row in cells.iter_mut().take(r1 + 1).skip(r0) {
        if inline::is_under(&row[c]) {
            row[c] = inline::set_under(&row[c], false);
        }
    }
    let mut text = inline::split_fill(&cells[r0][c]).1.trim().to_string();
    for row in cells.iter_mut().take(r1 + 1).skip(r0 + 1) {
        let other = inline::split_fill(&row[c]).1.trim().to_string();
        if !other.is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&other);
        }
        row[c] = inline::set_under("", true);
    }
    let fill = inline::split_fill(&cells[r0][c]).0.map(str::to_string);
    cells[r0][c] = inline::set_fill(&text, fill.as_deref());
}

/// Undo every vertical merge (before rows are moved, removed or sorted).
pub(super) fn unmerge_vertical(cells: &mut [Vec<String>]) {
    for row in cells.iter_mut() {
        for cell in row.iter_mut() {
            if inline::is_under(cell) {
                *cell = inline::set_under(cell, false);
            }
        }
    }
}

/// Give a merged cell back its columns and rows.
pub(super) fn split_cell(cells: &mut [Vec<String>], r: usize, c: usize) {
    for row in cells.iter_mut().skip(r + 1) {
        match row.get(c) {
            Some(t) if inline::is_under(t) => row[c] = inline::set_under(&row[c], false),
            _ => break,
        }
    }
    let n = inline::span_of(&cells[r][c]);
    if n > 1 {
        for k in 0..n {
            if let Some(cell) = cells[r].get_mut(c + k) {
                *cell = inline::set_span(cell, 1);
            }
        }
    }
}

/// Undo every merge of a table (before columns are added, removed or moved).
pub(super) fn split_all(cells: &mut [Vec<String>]) {
    for r in 0..cells.len() {
        for c in 0..cells[r].len() {
            split_cell(cells, r, c);
        }
    }
}

/// Whether a row has the filter text (any case) in the filtered column.
pub(super) fn row_matches(row: &[String], filter: &(usize, String)) -> bool {
    row.get(filter.0).is_some_and(|c| inline::split_fill(c).1.to_lowercase().contains(&filter.1.to_lowercase()))
}

/// The rows under the header ordered by one column: numbers as numbers, the rest as text without case.
pub(super) fn sort_rows(cells: &mut [Vec<String>], col: usize, ascending: bool) {
    let key = |row: &Vec<String>| -> String {
        row.get(col).map(|c| inline::split_fill(c).1.trim().to_lowercase()).unwrap_or_default()
    };
    let number = |s: &str| s.replace(['\'', ' ', '\u{a0}'], "").replace(',', ".").parse::<f64>().ok();
    unmerge_vertical(cells);
    if let Some((_, rest)) = cells.split_first_mut() {
        rest.sort_by(|a, b| {
            let (ka, kb) = (key(a), key(b));
            let o = match (number(&ka), number(&kb)) {
                (Some(x), Some(y)) => x.total_cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => ka.cmp(&kb),
            };
            if ascending {
                o
            } else {
                o.reverse()
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[[&str; 2]]) -> Vec<Vec<String>> {
        rows.iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect()
    }

    #[test]
    fn rows_sort_by_number_then_text_and_the_header_stays() {
        let mut t = table(&[["Name", "Qty"], ["b", "10"], ["a", "9"], ["c", "1 250"], ["d", "x"]]);
        sort_rows(&mut t, 1, true);
        let names: Vec<&str> = t.iter().map(|r| r[0].as_str()).collect();
        assert_eq!(names, ["Name", "a", "b", "c", "d"]);
        sort_rows(&mut t, 1, false);
        let names: Vec<&str> = t.iter().map(|r| r[0].as_str()).collect();
        assert_eq!(names, ["Name", "d", "c", "b", "a"]);
    }

    #[test]
    fn cells_merge_and_split_in_a_row() {
        let mut t = table(&[["a", "b"], ["c", "d"]]);
        t[1].push("e".into());
        t[0].push("f".into());
        merge_cells(&mut t, 1, 0, 1);
        assert_eq!(inline::span_of(&t[1][0]), 2);
        assert_eq!(inline::split_fill(&t[1][0]).1, "c d");
        assert_eq!(inline::span_of(&t[1][1]), 0);
        // merging again over a wider range replaces the first merge
        merge_cells(&mut t, 1, 0, 2);
        assert_eq!(inline::span_of(&t[1][0]), 3);
        split_cell(&mut t, 1, 0);
        assert!((0..3).all(|c| inline::span_of(&t[1][c]) == 1));
    }

    #[test]
    fn rows_merge_downwards_and_split_again() {
        let mut t = table(&[["H1", "H2"], ["a", "x"], ["b", "y"], ["c", "z"]]);
        merge_down(&mut t, 0, 1, 3);
        assert_eq!(inline::split_fill(&t[1][0]).1, "a b c");
        assert!(inline::is_under(&t[2][0]) && inline::is_under(&t[3][0]));
        assert!(!inline::is_under(&t[2][1]));
        merge_cells(&mut t, 1, 0, 1);
        assert_eq!(inline::span_of(&t[1][0]), 1, "a sideways merge over a downward one is refused");
        split_cell(&mut t, 1, 0);
        assert!((1..4).all(|r| !inline::is_under(&t[r][0])));
        merge_down(&mut t, 1, 1, 2);
        sort_rows(&mut t, 0, false);
        assert!(t.iter().all(|r| !inline::is_under(&r[1])), "a sort undoes vertical merges");
    }

    #[test]
    fn a_filter_keeps_rows_holding_the_text_whatever_the_case() {
        let t = table(&[["Anna", "x"], ["BOB", "y"]]);
        assert!(row_matches(&t[1], &(0, "bo".into())));
        assert!(!row_matches(&t[0], &(0, "bo".into())));
    }
}
