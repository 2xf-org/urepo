//! Deterministic topological order, and the cycle that prevents one.

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};

/// The nodes of `predecessors`, each after every node it lists, choosing the
/// smallest ready node first so that one graph always gives one order.
/// A node a set lists that is not a key is ignored.
///
/// # Errors
///
/// A cycle, from a node through the predecessors it waits for back to
/// itself, such as `[a, b, a]` when `a` waits for `b` and `b` for `a`.
pub(crate) fn sort<T, K, S>(predecessors: &BTreeMap<K, S>) -> Result<Vec<T>, Vec<T>>
where
    T: Ord + Clone,
    K: Borrow<T> + Ord,
    S: Borrow<BTreeSet<T>>,
{
    let mut waiting: BTreeMap<&T, usize> = BTreeMap::new();
    let mut successors: BTreeMap<&T, Vec<&T>> = BTreeMap::new();
    for (node, before) in predecessors {
        let node = node.borrow();
        let known: Vec<&T> = before
            .borrow()
            .iter()
            .filter(|first| predecessors.contains_key(*first))
            .collect();
        waiting.insert(node, known.len());
        for first in known {
            successors.entry(first).or_default().push(node);
        }
    }
    let mut ready: BTreeSet<&T> = waiting
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(node, _)| *node)
        .collect();
    let mut order = Vec::with_capacity(predecessors.len());
    while let Some(node) = ready.pop_first() {
        order.push(node.clone());
        for next in successors.get(node).into_iter().flatten() {
            let count = waiting
                .get_mut(next)
                .expect("every successor is a node of the graph");
            *count -= 1;
            if *count == 0 {
                ready.insert(next);
            }
        }
    }
    if order.len() == predecessors.len() {
        return Ok(order);
    }
    let placed: BTreeSet<&T> = order.iter().collect();
    Err(cycle(predecessors, &placed))
}

/// A cycle among the nodes that are not `placed`. Each of them waits for at
/// least one other that is not placed, so following those predecessors from
/// the smallest must revisit a node.
fn cycle<T, K, S>(predecessors: &BTreeMap<K, S>, placed: &BTreeSet<&T>) -> Vec<T>
where
    T: Ord + Clone,
    K: Borrow<T> + Ord,
    S: Borrow<BTreeSet<T>>,
{
    let blocked = |node: &T| !placed.contains(node) && predecessors.contains_key(node);
    let mut path: Vec<&T> = Vec::new();
    let mut node: &T = predecessors
        .keys()
        .map(Borrow::borrow)
        .find(|node| blocked(node))
        .expect("a graph without an order has a blocked node");
    loop {
        if let Some(start) = path.iter().position(|seen| *seen == node) {
            let mut cycle: Vec<T> = path[start..].iter().map(|node| (*node).clone()).collect();
            cycle.push(node.clone());
            return cycle;
        }
        path.push(node);
        node = predecessors[node]
            .borrow()
            .iter()
            .find(|first| blocked(first))
            .expect("a blocked node waits for another blocked node");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(
        edges: &[(&'static str, &[&'static str])],
    ) -> BTreeMap<&'static str, BTreeSet<&'static str>> {
        edges
            .iter()
            .map(|(node, before)| (*node, before.iter().copied().collect()))
            .collect()
    }

    #[test]
    fn each_node_follows_its_predecessors_and_ties_go_by_name() {
        let order = sort(&graph(&[
            ("c", &["a"]),
            ("b", &[]),
            ("a", &[]),
            ("d", &["c", "b"]),
        ]));
        assert_eq!(order, Ok(vec!["a", "b", "c", "d"]));
    }

    #[test]
    fn a_cycle_is_returned_from_its_first_node_back_to_it() {
        let order = sort(&graph(&[
            ("a", &[]),
            ("b", &["c"]),
            ("c", &["d"]),
            ("d", &["b"]),
        ]));
        assert_eq!(order, Err(vec!["b", "c", "d", "b"]));
    }
}
