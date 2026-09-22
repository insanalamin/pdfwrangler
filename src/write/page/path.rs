//! A [`PathObject`] onto path operators.

use crate::model::path::{PathCommand, PathObject};
use crate::write::content::ContentStream;

/// Writes the path's construction operators. The caller follows with a
/// painting operator (`f`, `S`) or with `W n` to clip.
///
/// A path whose first command is not a `MoveTo` is not a path PDF will
/// accept, so a leading `LineTo` is promoted rather than silently dropped;
/// that shape occurs in the wild and refusing the page over it helps nobody.
pub fn write_path(content: &mut ContentStream, path: &PathObject) {
    let mut open = false;
    for command in &path.commands {
        match *command {
            PathCommand::MoveTo { x, y } => {
                content.move_to(x, y);
                open = true;
            }
            PathCommand::LineTo { x, y } => {
                if open {
                    content.line_to(x, y);
                } else {
                    content.move_to(x, y);
                    open = true;
                }
            }
            PathCommand::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => {
                if !open {
                    content.move_to(x1, y1);
                    open = true;
                }
                content.curve_to(x1, y1, x2, y2, x3, y3);
            }
            PathCommand::ClosePath => {
                if open {
                    content.close_path();
                }
            }
        }
    }
}

/// Whether the path would paint nothing at all.
pub fn is_empty(path: &PathObject) -> bool {
    !path
        .commands
        .iter()
        .any(|c| !matches!(c, PathCommand::ClosePath))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emitted(commands: Vec<PathCommand>) -> String {
        let mut c = ContentStream::new();
        write_path(&mut c, &PathObject { commands });
        c.as_str().to_string()
    }

    #[test]
    fn a_path_writes_its_commands_in_order() {
        let out = emitted(vec![
            PathCommand::MoveTo { x: 0.0, y: 0.0 },
            PathCommand::LineTo { x: 10.0, y: 0.0 },
            PathCommand::CurveTo {
                x1: 12.0,
                y1: 2.0,
                x2: 12.0,
                y2: 8.0,
                x3: 10.0,
                y3: 10.0,
            },
            PathCommand::ClosePath,
        ]);
        assert_eq!(out, "0 0 m\n10 0 l\n12 2 12 8 10 10 c\nh\n");
    }

    #[test]
    fn a_path_that_forgets_to_start_is_started_and_an_empty_one_writes_nothing() {
        assert_eq!(
            emitted(vec![PathCommand::LineTo { x: 5.0, y: 5.0 }]),
            "5 5 m\n"
        );
        assert_eq!(emitted(vec![PathCommand::ClosePath]), "");
        assert!(is_empty(&PathObject {
            commands: vec![PathCommand::ClosePath]
        }));
        assert!(!is_empty(&PathObject {
            commands: vec![PathCommand::MoveTo { x: 0.0, y: 0.0 }]
        }));
    }
}
