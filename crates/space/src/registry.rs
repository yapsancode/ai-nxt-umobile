//! Custom floor plans made in the editor. The built-in sites stay templates; custom plans get ids
//! `custom-<n>` (`n` only ever goes up) and live in a process-wide registry so `Space::by_id` finds them.

use crate::Space;
use std::sync::RwLock;

static CUSTOM: RwLock<Vec<Space>> = RwLock::new(Vec::new());
/// The highest `n` ever handed out or loaded.
static HIGHEST: RwLock<u32> = RwLock::new(0);

/// `n` of an id like `custom-12`.
fn custom_number(id: &str) -> Option<u32> {
    id.strip_prefix("custom-")?.parse().ok()
}

fn read() -> std::sync::RwLockReadGuard<'static, Vec<Space>> {
    CUSTOM.read().unwrap_or_else(|e| e.into_inner())
}
fn write() -> std::sync::RwLockWriteGuard<'static, Vec<Space>> {
    CUSTOM.write().unwrap_or_else(|e| e.into_inner())
}

/// Ids of the custom floor plans, in creation order.
pub fn custom_ids() -> Vec<String> {
    read().iter().map(|s| s.id.clone()).collect()
}

/// A custom floor plan by id.
pub fn custom_space(id: &str) -> Option<Space> {
    read().iter().find(|s| s.id == id).cloned()
}

fn bump(n: u32) {
    let mut h = HIGHEST.write().unwrap_or_else(|e| e.into_inner());
    *h = (*h).max(n);
}

/// Put a custom plan back under the id it already has (loading from disk, or the browser restoring
/// its own plans). The id must look like `custom-<n>`.
pub fn load_custom(space: Space) -> Result<Space, String> {
    let n = custom_number(&space.id).ok_or_else(|| format!("{} is not a custom floor plan id", space.id))?;
    bump(n);
    let mut all = write();
    match all.iter().position(|s| s.id == space.id) {
        Some(i) => all[i] = space.clone(),
        None => all.push(space.clone()),
    }
    Ok(space)
}

/// Save a custom plan: an existing custom id (or any `custom-<n>` id) is kept and updated; an empty,
/// built-in or other id gets the next `custom-<n>`. The caller has already checked the plan.
pub fn save_custom(mut space: Space) -> Space {
    if custom_number(&space.id).is_none() {
        let next = {
            let mut h = HIGHEST.write().unwrap_or_else(|e| e.into_inner());
            *h += 1;
            *h
        };
        space.id = format!("custom-{next}");
    }
    // `load_custom` cannot fail now: the id is `custom-<n>`.
    load_custom(space.clone()).unwrap_or(space)
}

/// Remove a custom plan; false when there is no such custom plan.
pub fn delete_custom(id: &str) -> bool {
    let mut all = write();
    let before = all.len();
    all.retain(|s| s.id != id);
    all.len() != before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_plans_get_increasing_ids_and_are_found_by_id() {
        let a = save_custom(Space::demo_concourse());
        let b = save_custom(Space::demo_supermarket());
        let (na, nb) = (custom_number(&a.id).unwrap(), custom_number(&b.id).unwrap());
        assert!(nb > na, "{} then {}", a.id, b.id);
        assert_eq!(Space::by_id(&a.id).unwrap().name, a.name);
        assert!(Space::by_id(&b.id).is_some());
        // saving again under the same id updates in place
        let mut again = a.clone();
        again.name = "Renamed".into();
        assert_eq!(save_custom(again).id, a.id);
        assert_eq!(Space::by_id(&a.id).unwrap().name, "Renamed");
        // a deleted id is never handed out again
        assert!(delete_custom(&b.id));
        assert!(!delete_custom(&b.id));
        assert!(Space::by_id(&b.id).is_none());
        let c = save_custom(Space::demo_concourse());
        assert!(custom_number(&c.id).unwrap() > nb);
        assert!(delete_custom(&a.id) && delete_custom(&c.id));
    }

    #[test]
    fn built_in_ids_are_not_custom() {
        assert!(Space::is_builtin("demo-concourse"));
        assert!(load_custom(Space::demo_concourse()).is_err());
    }
}
