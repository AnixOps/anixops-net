//! The order of records whose order matters, such as routing rules: each carries a position in the payload field
//! [`ORDER_FIELD`]. Positions are spaced apart, so that moving one rule rewrites one record. Records merge one
//! by one, so a position merges with its record: the later write wins as a whole. Records sort by position, then
//! identifier; two devices that place different records at one position leave them next to each other.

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

/// The positions for a list in the user's order, given the position each item holds now (`None` for a new one).
/// The result goes up strictly. As many held positions as possible are kept; when there is no room between two
/// of them, the whole list is renumbered.
pub fn assign_order(held: &[Option<u64>]) -> Vec<u64> {
    fill(held, &longest_increasing(held))
        .unwrap_or_else(|| (1..).map(|n| n * STEP).take(held.len()).collect())
}

/// The indices of a longest strictly increasing run of the held positions, not necessarily adjacent.
fn longest_increasing(held: &[Option<u64>]) -> Vec<usize> {
    // `ends[n]`: the index that ends the best run of length n + 1 found so far.
    let mut ends: Vec<(u64, usize)> = Vec::new();
    let mut previous = vec![None; held.len()];
    for (index, position) in held.iter().enumerate() {
        let Some(position) = *position else {
            continue;
        };
        let at = ends.partition_point(|(end, _)| *end < position);
        previous[index] = at.checked_sub(1).map(|n| ends[n].1);
        if at == ends.len() {
            ends.push((position, index));
        } else {
            ends[at] = (position, index);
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
fn fill(held: &[Option<u64>], kept: &[usize]) -> Option<Vec<u64>> {
    let mut out: Vec<u64> = Vec::with_capacity(held.len());
    let anchors = kept.iter().map(|&at| (at, held[at]));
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

    fn increasing(positions: &[u64]) -> bool {
        positions.windows(2).all(|w| w[0] < w[1])
    }

    #[test]
    fn a_new_list_is_spaced_apart() {
        assert_eq!(assign_order(&[None, None]), vec![STEP, 2 * STEP]);
        assert!(assign_order(&[]).is_empty());
    }

    #[test]
    fn moving_or_inserting_one_item_changes_one_position() {
        let held = assign_order(&[None; 4]);
        for list in [
            [held[3], held[0], held[1], held[2]].map(Some).to_vec(),
            [held[1], held[2], held[3], held[0]].map(Some).to_vec(),
            vec![Some(held[0]), None, Some(held[1]), Some(held[2])],
        ] {
            let found = assign_order(&list);
            assert!(increasing(&found));
            let changed = list.iter().zip(&found).filter(|(a, b)| **a != Some(**b));
            assert_eq!(changed.count(), 1);
        }
    }

    #[test]
    fn no_room_renumbers_the_list() {
        for list in [
            vec![Some(1), None, Some(2)],
            vec![None, Some(0)],
            vec![Some(u64::MAX), None],
        ] {
            let found = assign_order(&list);
            assert!(increasing(&found));
            assert_eq!(found[0], STEP);
        }
    }
}
