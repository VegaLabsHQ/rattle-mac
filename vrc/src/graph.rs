//! The order of a build, in which each crate comes after the crates that it depends on.

/// Nodes that depend on each other: each on the one after it, and the last on the first.
#[derive(Debug, PartialEq, Eq)]
pub struct Cycle(pub Vec<usize>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    New,
    OnPath,
    Done,
}

/// Orders all nodes so that each comes after those that it depends on, even indirectly. For each node,
/// `dependencies` has the nodes that it depends on. One input always gives the same order.
///
/// # Errors
///
/// Gives a cycle if there is one.
///
/// # Panics
///
/// If a node depends on one that isn't there.
pub fn dependencies_first(dependencies: &[Vec<usize>]) -> Result<Vec<usize>, Cycle> {
    let mut order = Vec::with_capacity(dependencies.len());
    let mut states = vec![State::New; dependencies.len()];
    for start in 0..dependencies.len() {
        if states[start] != State::New {
            continue;
        }
        states[start] = State::OnPath;
        // Each node on the way from `start`, with how many of its dependencies have been followed.
        let mut path = vec![(start, 0)];
        while let Some((node, followed)) = path.last_mut() {
            let Some(&next) = dependencies[*node].get(*followed) else {
                states[*node] = State::Done;
                order.push(*node);
                path.pop();
                continue;
            };
            *followed += 1;
            match states[next] {
                State::New => {
                    states[next] = State::OnPath;
                    path.push((next, 0));
                }
                State::OnPath => {
                    let on_path = path.iter().map(|&(node, _)| node);
                    return Err(Cycle(on_path.skip_while(|&node| node != next).collect()));
                }
                State::Done => {}
            }
        }
    }
    Ok(order)
}
