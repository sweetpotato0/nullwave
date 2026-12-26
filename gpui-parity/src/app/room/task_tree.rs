use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) struct Node {
    pub index: usize,
    pub depth: usize,
    pub has_children: bool,
    pub child_count: usize,
}

pub(in crate::app) fn tree(
    rows: &[store::CollaborationTaskRow],
    collapsed: &HashSet<String>,
    query: &str,
    filter: Filter,
) -> Vec<Node> {
    let ids = rows
        .iter()
        .enumerate()
        .map(|(i, r)| (r.id.as_str(), i))
        .collect::<HashMap<_, _>>();
    let mut parent: Vec<_> = rows
        .iter()
        .map(|r| r.parent_id.as_deref().and_then(|id| ids.get(id).copied()))
        .collect();
    // Each row has at most one parent. Cut one edge per cycle, independent of folding.
    let mut seen = vec![0; rows.len()];
    for start in 0..rows.len() {
        let mut cursor = Some(start);
        while let Some(i) = cursor {
            if seen[i] != 0 {
                if seen[i] == start + 1 {
                    parent[i] = None;
                }
                break;
            }
            seen[i] = start + 1;
            cursor = parent[i];
        }
    }
    let query = query.trim().to_lowercase();
    let filtering = !query.is_empty() || filter != Filter::All;
    let mut keep = vec![!filtering; rows.len()];
    if filtering {
        for (i, row) in rows.iter().enumerate() {
            if !filter.matches(&row.status)
                || (!query.is_empty() && !row.title.to_lowercase().contains(&query))
            {
                continue;
            }
            let mut cursor = Some(i);
            while let Some(j) = cursor {
                if keep[j] {
                    break;
                }
                keep[j] = true;
                cursor = parent[j];
            }
        }
    }
    let mut children = vec![Vec::new(); rows.len()];
    let mut stack = Vec::new();
    for i in (0..rows.len()).rev().filter(|i| keep[*i]) {
        if let Some(p) = parent[i] {
            children[p].push(i);
        } else {
            stack.push((i, 0));
        }
    }
    let mut out = Vec::new();
    while let Some((index, depth)) = stack.pop() {
        let has_children = !children[index].is_empty();
        out.push(Node {
            index,
            depth,
            has_children,
            child_count: children[index].len(),
        });
        if filtering || !collapsed.contains(&rows[index].id) {
            stack.extend(children[index].iter().map(|i| (*i, depth + 1)));
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    fn task(id: &str, parent: Option<&str>) -> store::CollaborationTaskRow {
        store::CollaborationTaskRow {
            id: id.into(),
            parent_id: parent.map(str::to_owned),
            title: id.into(),
            objective: String::new(),
            status: "planning".into(),
            revision: 0,
        }
    }
    #[test]
    fn folding_excludes_descendants_even_if_child_arrives_first() {
        let rows = [
            task("child", Some("root")),
            task("root", None),
            task("leaf", Some("child")),
            task("orphan", Some("missing")),
        ];
        let draw = |collapsed: &HashSet<String>, query: &str| {
            tree(&rows, collapsed, query, Filter::All)
                .into_iter()
                .map(|n| (n.index, n.depth))
                .collect::<Vec<_>>()
        };
        assert_eq!(draw(&HashSet::new(), ""), [(1, 0), (0, 1), (2, 2), (3, 0)]);
        let folded = HashSet::from(["root".into()]);
        assert_eq!(draw(&folded, ""), [(1, 0), (3, 0)]);
        assert_eq!(draw(&folded, "LEAF"), [(1, 0), (0, 1), (2, 2)]);
        assert_eq!(draw(&folded, ""), [(1, 0), (3, 0)]);
    }
    #[test]
    fn cycles_have_one_root_and_fold_as_a_unit() {
        let rows = [
            task("a", Some("b")),
            task("b", Some("a")),
            task("c", Some("c")),
        ];
        let draw = |folded| {
            tree(&rows, &folded, "", Filter::All)
                .into_iter()
                .map(|n| (n.index, n.depth))
                .collect::<Vec<_>>()
        };
        assert_eq!(draw(HashSet::new()), [(0, 0), (1, 1), (2, 0)]);
        assert_eq!(draw(HashSet::from(["a".into()])), [(0, 0), (2, 0)]);
    }
    #[test]
    fn deep_chain_uses_no_recursion() {
        let rows = (0usize..10000)
            .map(|i| {
                task(
                    &i.to_string(),
                    i.checked_sub(1).map(|n| n.to_string()).as_deref(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            tree(&rows, &HashSet::new(), "", Filter::All)
                .last()
                .unwrap()
                .depth,
            9999
        );
    }

    #[test]
    fn keyboard_cursor_stays_inside_filtered_visible_rows() {
        let rows = [
            task("root", None),
            task("child", Some("root")),
            task("other", None),
        ];
        let collapsed = HashSet::new();
        assert_eq!(
            super::super::move_task_cursor(&rows, &collapsed, "child", Filter::All, None, 1,),
            Some("root".into())
        );
        assert_eq!(
            super::super::move_task_cursor(
                &rows,
                &collapsed,
                "child",
                Filter::All,
                Some("root"),
                1,
            ),
            Some("child".into())
        );
        assert_eq!(
            super::super::move_task_cursor(
                &rows,
                &collapsed,
                "child",
                Filter::All,
                Some("child"),
                1,
            ),
            Some("child".into())
        );
        let candidates = vec!["other".to_owned()];
        assert_eq!(
            super::super::move_task_cursor_with_candidates(
                &rows,
                &collapsed,
                "",
                Filter::All,
                None,
                1,
                Some(&candidates),
            ),
            Some("other".into())
        );
    }
}
