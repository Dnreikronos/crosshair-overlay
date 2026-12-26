use crate::model::{AppConfig, Crosshair};

const MAX_STEPS: usize = 100;

/// The active preset travels with the style so that undoing a preset switch cannot leave the old
/// style attached to the new preset's "Save Changes" button.
#[derive(Clone)]
struct Snapshot {
    style: Crosshair,
    active_preset: Option<String>,
}

impl Snapshot {
    fn of(config: &AppConfig) -> Self {
        Self {
            style: config.style.clone(),
            active_preset: config.active_preset.clone(),
        }
    }

    fn restore(&self, config: &mut AppConfig) {
        config.style = self.style.clone();
        config.active_preset = self.active_preset.clone();
    }
}

pub struct History {
    current: Snapshot,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
}

impl History {
    pub fn new(config: &AppConfig) -> Self {
        Self {
            current: Snapshot::of(config),
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// Records the style as one undo step if it changed since the last call.
    pub fn commit(&mut self, config: &AppConfig) {
        if config.style == self.current.style {
            if config.active_preset != self.current.active_preset {
                self.current.active_preset = config.active_preset.clone();
            }
            return;
        }
        let previous = std::mem::replace(&mut self.current, Snapshot::of(config));
        self.undo.push(previous);
        if self.undo.len() > MAX_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, config: &mut AppConfig) -> bool {
        self.commit(config);
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        previous.restore(config);
        self.redo
            .push(std::mem::replace(&mut self.current, previous));
        true
    }

    pub fn redo(&mut self, config: &mut AppConfig) -> bool {
        self.commit(config);
        let Some(next) = self.redo.pop() else {
            return false;
        };
        next.restore(config);
        self.undo.push(std::mem::replace(&mut self.current, next));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_and_redo_restore_style_and_preset() {
        let mut config = AppConfig::default();
        config.save_or_create_preset("A");
        let mut history = History::new(&config);

        config.style.layers[0].length = 30.0;
        config.save_or_create_preset("B");
        history.commit(&config);

        assert!(history.undo(&mut config));
        assert_eq!(config.active_preset.as_deref(), Some("A"));
        assert_eq!(config.style, Crosshair::default());
        assert!(!history.undo(&mut config));

        assert!(history.redo(&mut config));
        assert_eq!(config.active_preset.as_deref(), Some("B"));
        assert_eq!(config.style.layers[0].length, 30.0);
        assert!(!history.can_redo());
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut config = AppConfig::default();
        let mut history = History::new(&config);
        config.style.layers[0].length = 30.0;
        history.commit(&config);
        history.undo(&mut config);
        config.style.layers[0].length = 40.0;
        history.commit(&config);
        assert!(!history.can_redo());
        assert!(history.can_undo());
    }
}
