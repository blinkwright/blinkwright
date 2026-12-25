//! Where the user has been in the code, for the arrows beside the tabs.

use std::path::{Path, PathBuf};

use gpui_kit::component::input::Position;

const MOST: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    pub path: PathBuf,
    pub position: Position,
}

impl Place {
    /// A few letters further on is not another place.
    fn is_near(&self, other: &Self) -> bool {
        self.path == other.path && self.position.line == other.position.line
    }
}

/// Like the history of a browser: a new jump forgets what was ahead.
#[derive(Default)]
pub(crate) struct Places {
    behind: Vec<Place>,
    ahead: Vec<Place>,
}

impl Places {
    /// The user goes from here to another place.
    pub fn leave(&mut self, here: Place) {
        self.ahead.clear();
        add(&mut self.behind, here);
    }

    /// The place before, unless there is none.
    pub fn back(&mut self, here: Option<Place>) -> Option<Place> {
        travel(&mut self.behind, &mut self.ahead, here)
    }

    /// Undoes going back.
    pub fn forward(&mut self, here: Option<Place>) -> Option<Place> {
        travel(&mut self.ahead, &mut self.behind, here)
    }

    pub fn can_go_back(&self) -> bool {
        !self.behind.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.ahead.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Changes the paths for which `new_path` has another one.
    pub fn renamed(&mut self, new_path: impl Fn(&Path) -> Option<PathBuf>) {
        for place in self.behind.iter_mut().chain(&mut self.ahead) {
            if let Some(path) = new_path(&place.path) {
                place.path = path;
            }
        }
    }
}

fn add(places: &mut Vec<Place>, place: Place) {
    if places.last().is_some_and(|last| last.is_near(&place)) {
        places.pop();
    }
    if places.len() == MOST {
        places.remove(0);
    }
    places.push(place);
}

fn travel(from: &mut Vec<Place>, to: &mut Vec<Place>, here: Option<Place>) -> Option<Place> {
    let is_here = |place: &Place| here.as_ref().is_some_and(|here| here.is_near(place));
    // Files can be deleted meanwhile.
    let next = std::iter::from_fn(|| from.pop()).find(|p| !is_here(p) && p.path.is_file())?;
    if let Some(here) = here {
        add(to, here);
    }
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::{Place, Places, Position};

    fn at(line: u32) -> Place {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let position = Position::new(line, 0);
        Place { path, position }
    }

    #[test]
    fn back_and_forward_visit_the_same_places() {
        let mut places = Places::default();
        assert_eq!(places.back(Some(at(1))), None);
        places.leave(at(1));
        places.leave(at(2));
        // The user stands on line 3 now.
        assert_eq!(places.back(Some(at(3))), Some(at(2)));
        assert_eq!(places.back(Some(at(2))), Some(at(1)));
        assert!(!places.can_go_back());
        assert_eq!(places.forward(Some(at(1))), Some(at(2)));
        assert_eq!(places.forward(Some(at(2))), Some(at(3)));
        assert!(!places.can_go_forward());
        assert_eq!(places.back(Some(at(3))), Some(at(2)));
        places.leave(at(2));
        assert!(
            !places.can_go_forward(),
            "a new jump forgets what was ahead"
        );
    }

    #[test]
    fn leaves_out_deleted_files_and_the_same_line() {
        let mut places = Places::default();
        places.leave(at(1));
        let gone = Place {
            path: "deleted.c".into(),
            ..at(9)
        };
        places.leave(gone);
        places.leave(at(4));
        places.leave(at(4));
        assert_eq!(places.back(Some(at(4))), Some(at(1)));
    }
}
