//! Column widths.

use super::*;

/// Column widths follow the content: a short "Date" column stays narrow, a long "Status" one grows.
pub(super) fn column_widths(cells: &[Vec<String>], width: f32) -> Vec<f32> {
    let cols = cells.first().map_or(1, Vec::len);
    let total = (width - 40.0).max(60.0 * cols as f32);
    let weights: Vec<f32> = (0..cols)
        .map(|c| {
            let lens: Vec<usize> =
                cells.iter().map(|r| r.get(c).map_or(0, |t| visible_len(inline::split_fill(t).1))).collect();
            let avg = lens.iter().sum::<usize>() as f32 / lens.len().max(1) as f32;
            let max = lens.iter().copied().max().unwrap_or(0) as f32;
            (0.6 * avg + 0.4 * max.min(120.0)).clamp(8.0, 90.0)
        })
        .collect();
    let sum: f32 = weights.iter().sum();
    // never narrower than the longest word, so words are not cut in the middle
    let char_w = 7.0 * theme::body_scale();
    let mins: Vec<f32> = (0..cols)
        .map(|c| {
            let longest = cells
                .iter()
                .filter_map(|r| r.get(c))
                .map(|t| inline::strip(inline::split_fill(t).1))
                .flat_map(|t| t.split_whitespace().map(|w| w.chars().count()).collect::<Vec<_>>())
                .max()
                .unwrap_or(0) as f32;
            (longest * char_w + 26.0).clamp(60.0, total * 0.4)
        })
        .collect();
    let min_sum: f32 = mins.iter().sum();
    if min_sum >= total {
        mins.iter().map(|m| m * total / min_sum).collect()
    } else {
        let extra = total - min_sum;
        (0..cols).map(|c| mins[c] + extra * weights[c] / sum).collect()
    }
}
