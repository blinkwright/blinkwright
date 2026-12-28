//! Literal fields used for discovery. Leave imports and YAML evaluation to west.

#[derive(Default)]
pub(super) struct Project<'a> {
    pub name: &'a str,
    pub revision: &'a str,
    pub path: &'a str,
}

fn literal(value: &str) -> Option<&str> {
    let value = value.trim();
    if let Some(quote @ ('\'' | '"')) = value.chars().next() {
        let (quoted, rest) = value[1..].split_once(quote)?;
        let rest = rest.trim_start();
        return (rest.is_empty() || rest.starts_with('#')).then_some(quoted);
    }
    let value = value.split_once(" #").map_or(value, |(value, _)| value);
    (!value.starts_with(['#', '*', '&', '!', '|', '>', '[', '{'])).then(|| value.trim_end())
}

/// Only fields at the indentation of the list item belong to the project.
/// A bare list is also accepted for old, partial manifests.
pub(super) fn projects(text: &str) -> Vec<Project<'_>> {
    let mut lines = text
        .lines()
        .filter(|line| {
            let line = line.trim();
            !line.is_empty() && !line.starts_with('#')
        })
        .peekable();
    if !lines
        .peek()
        .is_some_and(|line| line.trim_start().starts_with("- "))
    {
        let section = lines.find(|line| {
            line.trim()
                .strip_prefix("projects:")
                .is_some_and(|rest| rest.trim().is_empty() || rest.trim_start().starts_with('#'))
        });
        let Some(section) = section else {
            return Vec::new();
        };
        if let Some(first) = lines.peek()
            && indent(first) < indent(section)
        {
            return Vec::new();
        }
    }
    let Some(depth) = lines.peek().map(|line| indent(line)) else {
        return Vec::new();
    };
    let mut list = Vec::new();
    let mut field = depth + 2;
    for line in lines {
        let here = indent(line);
        let value = if here == depth {
            let Some(first) = line.trim_start().strip_prefix("- ") else {
                break;
            };
            list.push(Project::default());
            field = depth + 2 + indent(first);
            first.trim_start()
        } else if here < depth {
            break;
        } else if here == field {
            line.trim_start()
        } else {
            continue;
        };
        let Some((key, raw)) = value.split_once(':') else {
            continue;
        };
        let Some(value) = literal(raw) else { continue };
        let Some(item) = list.last_mut() else { break };
        match key.trim_end() {
            "name" => item.name = value,
            "revision" => item.revision = value,
            "path" => item.path = value,
            _ => {}
        }
    }
    list
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}
