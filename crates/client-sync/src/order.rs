//! The order of records whose order matters, such as routing rules: each carries a position in the payload field
//! [`ORDER_FIELD`]. Positions are spaced apart, so that moving one rule rewrites one record. Records merge one
//! by one, so a position merges with its record: the later write wins as a whole. The order is (position,
//! identifier): two devices that place different records at one position leave them next to each other.

use crate::Record;

/// The payload field holding a record's position, an unsigned integer.
pub const ORDER_FIELD: &str = "order";
/// The space left between positions.
const STEP: u64 = 1 << 32;

/// The sort key of a record: one without a position goes last.
pub fn order_key(record: &Record) -> (u64, &str) {
    let position = record
        .payload
        .get(ORDER_FIELD)
        .and_then(serde_json::Value::as_u64);
    (position.unwrap_or(u64::MAX), &record.id)
}

/// The positions for a list in the user's order, given each item's identifier and the position it holds now
/// (`None` for a new one). Take the held positions from the [`crate::Base`], which says what the local list
/// reflects, not from the replica. Sorted by (position, identifier) the result gives the list's order. As many
/// held positions as possible are kept, equal ones included; when there is no room between two of them, the
/// whole list is renumbered.
pub fn assign_order(held: &[(&str, Option<u64>)]) -> Vec<u64> {
    fill(held, &longest_increasing(held))
        .unwrap_or_else(|| (1..).map(|n| n * STEP).take(held.len()).collect())
}

/// The indices of a longest run, not necessarily adjacent, of held items that are in (position, identifier)
/// order.
fn longest_increasing(held: &[(&str, Option<u64>)]) -> Vec<usize> {
    // `ends[n]`: the index that ends the best run of length n + 1 found so far.
    let mut ends: Vec<((u64, &str), usize)> = Vec::new();
    let mut previous = vec![None; held.len()];
    for (index, &(id, position)) in held.iter().enumerate() {
        let Some(position) = position else {
            continue;
        };
        let key = (position, id);
        let at = ends.partition_point(|(end, _)| *end < key);
        previous[index] = at.checked_sub(1).map(|n| ends[n].1);
        if at == ends.len() {
            ends.push((key, index));
        } else {
            ends[at] = (key, index);
        }
    }
    let mut run = Vec::new();
    let mut next = ends.last().map(|(_, index)| *index);
    while let Some(index) = next {
        run.push(index);
        next = previous[index];
    }
    run.reverse();
    run
}

/// Fills the gaps around the kept positions; `None` when one of them is too small.
fn fill(held: &[(&str, Option<u64>)], kept: &[usize]) -> Option<Vec<u64>> {
    let mut out: Vec<u64> = Vec::with_capacity(held.len());
    let anchors = kept.iter().map(|&at| (at, held[at].1));
    for (at, anchor) in anchors.chain([(held.len(), None)]) {
        let count = (at - out.len()) as u64;
        let low = out.last().copied().unwrap_or(0);
        let step = match anchor {
            Some(high) => (high.checked_sub(low)? / (count + 1)).min(STEP),
            None => STEP,
        };
        if count > 0 && step == 0 {
            return None;
        }
        // Before the first kept position, count down from it; elsewhere count up from the one below.
        let start = match anchor {
            Some(high) if out.is_empty() => high - step * (count + 1),
            _ => low,
        };
        for n in 1..=count {
            out.push(start.checked_add(step.checked_mul(n)?)?);
        }
        out.extend(anchor);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDS: [&str; 6] = ["a", "b", "c", "d", "e", "f"];

    fn increasing(positions: &[u64]) -> bool {
        positions.windows(2).all(|w| w[0] < w[1])
    }

    /// The items in this order, identified by their index into `IDS`.
    fn list(items: &[(usize, Option<u64>)]) -> Vec<(&'static str, Option<u64>)> {
        items.iter().map(|&(id, at)| (IDS[id], at)).collect()
    }

    #[test]
    fn a_new_list_is_spaced_apart() {
        let new = list(&[(0, None), (1, None)]);
        assert_eq!(assign_order(&new), vec![STEP, 2 * STEP]);
        assert!(assign_order(&[]).is_empty());
    }

    #[test]
    fn moving_or_inserting_one_item_changes_one_position() {
        let at: Vec<Option<u64>> = (1..=4).map(|n| Some(n * STEP)).collect();
        for items in [
            vec![(3, at[3]), (0, at[0]), (1, at[1]), (2, at[2])],
            vec![(1, at[1]), (2, at[2]), (3, at[3]), (0, at[0])],
            vec![(0, at[0]), (4, None), (1, at[1]), (2, at[2])],
        ] {
            let held = list(&items);
            let found = assign_order(&held);
            assert!(increasing(&found));
            let changed = held.iter().zip(&found).filter(|(a, b)| a.1 != Some(**b));
            assert_eq!(changed.count(), 1);
        }
    }

    #[test]
    fn equal_positions_in_identifier_order_are_kept() {
        let tied = list(&[(0, Some(5)), (1, Some(5)), (2, Some(5))]);
        assert_eq!(assign_order(&tied), vec![5, 5, 5]);
        let appended = list(&[(0, Some(5)), (1, Some(5)), (2, None)]);
        assert_eq!(assign_order(&appended), vec![5, 5, 5 + STEP]);
        // Swapped against the identifiers: one of the two moves.
        let swapped = list(&[(1, Some(5)), (0, Some(5))]);
        let found = assign_order(&swapped);
        assert!((found[0], IDS[1]) < (found[1], IDS[0]));
        assert_eq!(found.iter().filter(|p| **p != 5).count(), 1);
    }

    #[test]
    fn no_room_renumbers_the_list() {
        for items in [
            vec![(0, Some(1)), (1, None), (2, Some(2))],
            vec![(0, None), (1, Some(0))],
            vec![(0, Some(u64::MAX)), (1, None)],
        ] {
            let found = assign_order(&list(&items));
            assert!(increasing(&found));
            assert_eq!(found[0], STEP);
        }
    }
}
