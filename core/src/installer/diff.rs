//! The line diff between a settings file and its changed text, as Setup and Settings show it:
//! each changed run of lines with up to three unchanged lines around it.

/// Unchanged lines shown before and after each change.
const CONTEXT: usize = 3;
/// The most cells the line matcher fills before it shows a change as all removed, then all
/// added; settings files stay far below it.
const MAX_CELLS: usize = 4_000_000;

/// Whether a line of the change stays, is added or is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LineKind {
    /// Unchanged, shown around a change.
    Context,
    /// Added by the change.
    Added,
    /// Removed by the change.
    Removed,
}

/// One line of the change, without its line ending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    /// What happens to it.
    pub kind: LineKind,
    /// The line as it is in the file.
    pub text: String,
}

/// One run of changed lines with its context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// The first line's number in the file before the change, counted from 1.
    pub old_start: usize,
    /// The first line's number in the file after the change, counted from 1.
    pub new_start: usize,
    /// The lines, in file order.
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Keep,
    Remove,
    Add,
}

/// The hunks that turn `before` into `after`; none when they hold the same lines.
pub(super) fn hunks(before: &str, after: &str) -> Vec<Hunk> {
    let old = lines(before);
    let new = lines(after);
    let ops = ops(&old, &new);
    let mut shown = vec![false; ops.len()];
    for (index, op) in ops.iter().enumerate() {
        if *op != Op::Keep {
            let start = index.saturating_sub(CONTEXT);
            let end = (index + CONTEXT + 1).min(ops.len());
            shown[start..end].iter_mut().for_each(|cell| *cell = true);
        }
    }
    let mut hunks: Vec<Hunk> = Vec::new();
    let (mut old_at, mut new_at) = (0, 0);
    let mut open = false;
    for (index, op) in ops.iter().enumerate() {
        if shown[index] {
            if !open {
                hunks.push(Hunk {
                    old_start: old_at + 1,
                    new_start: new_at + 1,
                    lines: Vec::new(),
                });
                open = true;
            }
            let (kind, text) = match op {
                Op::Keep => (LineKind::Context, old[old_at]),
                Op::Remove => (LineKind::Removed, old[old_at]),
                Op::Add => (LineKind::Added, new[new_at]),
            };
            if let Some(hunk) = hunks.last_mut() {
                hunk.lines.push(DiffLine {
                    kind,
                    text: text.to_owned(),
                });
            }
        } else {
            open = false;
        }
        match op {
            Op::Keep => {
                old_at += 1;
                new_at += 1;
            }
            Op::Remove => old_at += 1,
            Op::Add => new_at += 1,
        }
    }
    hunks
}

fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n')
        .map(|line| line.trim_end_matches('\n').trim_end_matches('\r'))
        .collect()
}

/// The edit script from `old` to `new`: the longest common run of lines kept, removals before
/// additions at each change.
fn ops(old: &[&str], new: &[&str]) -> Vec<Op> {
    let prefix = old
        .iter()
        .zip(new)
        .take_while(|(left, right)| left == right)
        .count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(left, right)| left == right)
        .count();
    let old_middle = &old[prefix..old.len() - suffix];
    let new_middle = &new[prefix..new.len() - suffix];
    let mut ops = vec![Op::Keep; prefix];
    ops.extend(middle_ops(old_middle, new_middle));
    ops.extend(std::iter::repeat_n(Op::Keep, suffix));
    ops
}

fn middle_ops(old: &[&str], new: &[&str]) -> Vec<Op> {
    let width = new.len() + 1;
    if (old.len() + 1).saturating_mul(width) > MAX_CELLS {
        let mut ops = vec![Op::Remove; old.len()];
        ops.extend(std::iter::repeat_n(Op::Add, new.len()));
        return ops;
    }
    let mut common = vec![0_u32; (old.len() + 1) * width];
    for row in (0..old.len()).rev() {
        for column in (0..new.len()).rev() {
            common[row * width + column] = if old[row] == new[column] {
                common[(row + 1) * width + column + 1] + 1
            } else {
                common[(row + 1) * width + column].max(common[row * width + column + 1])
            };
        }
    }
    let mut ops = Vec::with_capacity(old.len() + new.len());
    let (mut row, mut column) = (0, 0);
    while row < old.len() && column < new.len() {
        if old[row] == new[column] {
            ops.push(Op::Keep);
            row += 1;
            column += 1;
        } else if common[(row + 1) * width + column] >= common[row * width + column + 1] {
            ops.push(Op::Remove);
            row += 1;
        } else {
            ops.push(Op::Add);
            column += 1;
        }
    }
    ops.extend(std::iter::repeat_n(Op::Remove, old.len() - row));
    ops.extend(std::iter::repeat_n(Op::Add, new.len() - column));
    ops
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(hunk: &Hunk) -> String {
        hunk.lines
            .iter()
            .map(|line| match line.kind {
                LineKind::Context => ' ',
                LineKind::Added => '+',
                LineKind::Removed => '-',
            })
            .collect()
    }

    #[test]
    fn test_hunks_same_text_gives_none() {
        assert!(hunks("a\nb\n", "a\nb\n").is_empty());
    }

    #[test]
    fn test_hunks_show_three_context_lines_and_line_numbers() {
        let before = "1\n2\n3\n4\n5\n6\n7\n8\n";
        let after = "1\n2\n3\n4\nnew\n5\n6\n7\n8\n";

        let hunks = hunks(before, after);

        assert_eq!(hunks.len(), 1);
        assert_eq!(kinds(&hunks[0]), "   +   ");
        assert_eq!((hunks[0].old_start, hunks[0].new_start), (2, 2));
        assert_eq!(hunks[0].lines[3].text, "new");
    }

    #[test]
    fn test_hunks_split_distant_changes_and_put_removals_first() {
        let before: String = (1..=20).map(|n| format!("line {n}\n")).collect();
        let after = before
            .replace("line 2\n", "line two\n")
            .replace("line 18\n", "line eighteen\n");

        let hunks = hunks(&before, &after);

        assert_eq!(hunks.len(), 2);
        assert_eq!(kinds(&hunks[0]), " -+   ");
        assert_eq!(hunks[1].old_start, 15);
        assert_eq!(kinds(&hunks[1]), "   -+  ");
    }

    #[test]
    fn test_hunks_strip_crlf_and_handle_a_missing_final_newline() {
        let hunks = hunks("a\r\nb", "a\r\nb\r\nc\r\n");

        assert_eq!(kinds(&hunks[0]), "  +");
        assert_eq!(hunks[0].lines[1].text, "b");
        assert_eq!(hunks[0].lines[2].text, "c");
    }
}
