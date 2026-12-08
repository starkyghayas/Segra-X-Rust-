//! The Rust port of `HotkeyBroker/Segra.Hotkeys/HotkeyPollerState.cs`.
//!
//! Replace each `unimplemented!` with the port of the source function. Return `Err` where
//! the source throws or raises: the caller gets an error there too. After changing a
//! signature, run `rust-anything refresh` to regenerate the bindings. `rust-anything diff` checks
//! behavior against what the source recorded.

#![forbid(unsafe_code)]

/// Port of `Replay` (`HotkeyBroker/Segra.Hotkeys/HotkeyPollerState.cs:78`).
pub fn replay(trace: String) -> Result<String, String> {
    let fields: Vec<&str> = trace.split('#').collect();
    if fields.len() < 2 {
        return Ok(String::new());
    }

    let Some(bindings) = parse_bindings(fields[0]) else {
        return Ok(String::new());
    };
    let Some(mut down) = parse_keys(fields[1]) else {
        return Ok(String::new());
    };

    let mut state = PollerState::default();
    state.set_bindings(bindings, &down);
    let mut fired = Vec::new();

    for frame in &fields[2..] {
        let Some(next_down) = parse_keys(frame) else {
            return Ok(String::new());
        };
        down = next_down;
        if let Some(id) = state.tick(&down) {
            fired.push(id.to_string());
        }
    }

    Ok(fired.join(","))
}

#[derive(Default)]
pub(crate) struct PollerState {
    bindings: Vec<Binding>,
}

struct Binding {
    id: i32,
    keys: Vec<i32>,
    was_down: bool,
}

impl PollerState {
    pub(crate) fn set_bindings(
        &mut self,
        bindings: Vec<(i32, Vec<i32>)>,
        down: &std::collections::HashSet<i32>,
    ) {
        self.bindings = bindings
            .into_iter()
            .filter(|(_, keys)| !keys.is_empty())
            .map(|(id, keys)| {
                let was_down = all_down(&keys, down);
                Binding { id, keys, was_down }
            })
            .collect();
    }

    pub(crate) fn tick(&mut self, down: &std::collections::HashSet<i32>) -> Option<i32> {
        let mut fired: Option<(i32, usize)> = None;
        for binding in &mut self.bindings {
            let is_down = all_down(&binding.keys, down);
            if is_down
                && !binding.was_down
                && fired.is_none_or(|(_, key_count)| binding.keys.len() > key_count)
            {
                fired = Some((binding.id, binding.keys.len()));
            }
            binding.was_down = is_down;
        }
        fired.map(|(id, _)| id)
    }
}

fn all_down(keys: &[i32], down: &std::collections::HashSet<i32>) -> bool {
    keys.iter().all(|key| down.contains(key))
}

fn parse_bindings(input: &str) -> Option<Vec<(i32, Vec<i32>)>> {
    if input.is_empty() {
        return Some(Vec::new());
    }

    input
        .split(',')
        .map(|item| {
            let (id, keys) = item.split_once(':')?;
            if id.is_empty() {
                return None;
            }
            let id = parse_i32(id)?;
            let keys = parse_key_list(&keys.replace('+', ","))?;
            Some((id, keys))
        })
        .collect()
}

fn parse_keys(input: &str) -> Option<std::collections::HashSet<i32>> {
    Some(parse_key_list(input)?.into_iter().collect())
}

fn parse_key_list(input: &str) -> Option<Vec<i32>> {
    if input.is_empty() {
        return Some(Vec::new());
    }
    input.split(',').map(parse_i32).collect()
}

fn parse_i32(input: &str) -> Option<i32> {
    input.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_binding_is_seeded_and_only_fires_after_release_and_press() {
        assert_eq!(replay("1:65+17#65,17#65,17##65,17".into()), Ok("1".into()));
    }

    #[test]
    fn most_specific_new_press_wins_and_unrelated_keys_do_not_block() {
        assert_eq!(replay("1:65,2:65+17#0#17,65,90".into()), Ok("2".into()));
    }

    #[test]
    fn held_key_fires_once_until_released() {
        assert_eq!(replay("8:70#0#70#70#0#70".into()), Ok("8,8".into()));
    }

    #[test]
    fn empty_bindings_are_ignored_and_equal_specificity_keeps_first() {
        assert_eq!(replay("1:#0#0".into()), Ok(String::new()));
        assert_eq!(replay("3:65,4:66#0#65,66".into()), Ok("3".into()));
    }

    #[test]
    fn malformed_traces_return_empty_output() {
        assert_eq!(replay("not-a-trace".into()), Ok(String::new()));
        assert_eq!(replay("1:x#0#65".into()), Ok(String::new()));
    }
}
