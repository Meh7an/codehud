/// What a control's owner says about it: four of the nine states (D036). The other five come
/// from input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Status {
    /// Nothing to say: the control works as usual.
    #[default]
    Ready,
    /// It cannot be used now; aimed or focused, it still says why (its note).
    Disabled,
    /// Its action is running.
    Working,
    /// Its action failed; it can be used again.
    Error,
    /// Its action finished, or it is the current one (a sidebar item).
    Done,
}

impl Status {
    /// Whether a click, Return, Space or the confirm button acts on the control.
    #[must_use]
    pub fn takes_input(self) -> bool {
        matches!(self, Self::Ready | Self::Error | Self::Done)
    }
}

/// The nine states of the kit (D036), as the component sheet's columns name them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum State {
    /// At rest.
    Default,
    /// The pointer is over it.
    PointerOver,
    /// The controller's cursor is on it: the strongest highlight.
    Aimed,
    /// The keyboard's cursor is on it.
    Focused,
    /// A pointer, key or button is down on it.
    Pressed,
    /// It cannot be used now.
    Disabled,
    /// Its action is running.
    Working,
    /// Its action failed.
    Error,
    /// Its action finished, or it is the current one.
    Done,
}

/// Everything that decides how one part of a control looks right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Visual {
    /// What its owner says.
    pub status: Status,
    /// The pointer is over the part.
    pub pointer_over: bool,
    /// A pointer, key or button is down on the part.
    pub pressed: bool,
    /// The cursor is on the part and a controller moved it last.
    pub aimed: bool,
    /// The cursor is on the part and a key moved it last.
    pub focused: bool,
}

impl Visual {
    /// The strongest of the part's states: disabled and working first, since they change what
    /// input does, then input from the most to the least deliberate, then the owner's result.
    #[must_use]
    pub fn state(&self) -> State {
        match self.status {
            Status::Disabled => State::Disabled,
            Status::Working => State::Working,
            _ if self.pressed => State::Pressed,
            _ if self.aimed => State::Aimed,
            _ if self.focused => State::Focused,
            _ if self.pointer_over => State::PointerOver,
            Status::Error => State::Error,
            Status::Done => State::Done,
            Status::Ready => State::Default,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_state_puts_disabled_over_input_and_input_over_results() {
        let aimed_error = Visual {
            status: Status::Error,
            aimed: true,
            ..Visual::default()
        };
        let pressed_disabled = Visual {
            status: Status::Disabled,
            pressed: true,
            ..Visual::default()
        };
        let done = Visual {
            status: Status::Done,
            ..Visual::default()
        };

        assert_eq!(aimed_error.state(), State::Aimed);
        assert_eq!(pressed_disabled.state(), State::Disabled);
        assert_eq!(done.state(), State::Done);
        assert_eq!(Visual::default().state(), State::Default);
    }

    #[test]
    fn test_only_disabled_and_working_refuse_input() {
        assert!(Status::Ready.takes_input());
        assert!(Status::Error.takes_input());
        assert!(Status::Done.takes_input());
        assert!(!Status::Disabled.takes_input());
        assert!(!Status::Working.takes_input());
    }
}
