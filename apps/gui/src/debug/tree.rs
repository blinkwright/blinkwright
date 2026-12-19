//! Variables with members that can be opened.

use std::collections::{HashMap, HashSet};

use api::{Variable, Watched};

#[derive(Default)]
pub struct Tree {
    pub roots: Vec<String>,
    opened: HashSet<String>,
    values: HashMap<String, Watched>,
    /// Texts before the program ran the last time.
    previous: HashMap<String, String>,
}

/// One line of the tree.
pub struct Row {
    pub depth: usize,
    pub name: String,
    pub expression: String,
    /// `None` until the engine has answered.
    pub value: Option<Watched>,
    pub opened: bool,
    /// Different from the last time the program stood still.
    pub changed: bool,
}

impl Row {
    pub fn variable(&self) -> Option<&Variable> {
        match &self.value {
            Some(Watched::Value(value)) => Some(value),
            _ => None,
        }
    }

    pub fn can_open(&self) -> bool {
        self.variable().is_some_and(|v| !v.children.is_empty())
    }
}

impl Tree {
    pub fn toggle(&mut self, expression: &str) {
        if !self.opened.remove(expression) {
            self.opened.insert(expression.into());
        }
    }

    pub fn set(&mut self, expression: String, value: Watched) {
        self.values.insert(expression, value);
    }

    /// Remembers the texts, so that later ones can be compared.
    pub fn remember(&mut self) {
        let texts = self.values.iter().filter_map(|(expression, value)| {
            let Watched::Value(value) = value else {
                return None;
            };
            Some((expression.clone(), value.text.clone()))
        });
        self.previous = texts.collect();
    }

    pub fn forget_values(&mut self) {
        self.values.clear();
    }

    pub fn clear(&mut self) {
        self.forget_values();
        self.previous.clear();
        self.roots.clear();
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for root in &self.roots {
            self.add(0, root, root, &mut rows);
        }
        rows
    }

    fn add(&self, depth: usize, name: &str, expression: &str, rows: &mut Vec<Row>) {
        let value = self.values.get(expression);
        let opened = self.opened.contains(expression);
        let text = match value {
            Some(Watched::Value(value)) => Some(&value.text),
            _ => None,
        };
        let previous = self.previous.get(expression);
        rows.push(Row {
            depth,
            name: name.into(),
            expression: expression.into(),
            value: value.cloned(),
            opened,
            changed: text.is_some() && previous.is_some() && text != previous,
        });
        if let (true, Some(Watched::Value(value))) = (opened, value) {
            for child in &value.children {
                self.add(depth + 1, &child.name, &child.expression, rows);
            }
        }
    }

    pub fn expressions(&self) -> Vec<String> {
        self.rows().into_iter().map(|row| row.expression).collect()
    }

    /// Visible lines that have no value yet.
    pub fn missing(&self) -> Vec<String> {
        let rows = self.rows().into_iter();
        rows.filter(|row| row.value.is_none())
            .map(|row| row.expression)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use api::Child;

    use super::*;

    fn value(text: &str, children: &[&str]) -> Watched {
        let child = |name: &&str| Child {
            name: (*name).into(),
            expression: format!("motor.{name}"),
        };
        Watched::Value(Variable {
            text: text.into(),
            type_name: String::new(),
            address: None,
            number: None,
            children: children.iter().map(child).collect(),
            writable: true,
        })
    }

    #[test]
    fn opens_members_and_marks_changes() {
        let mut tree = Tree {
            roots: vec!["motor".into(), "now".into()],
            ..Tree::default()
        };
        tree.set("motor".into(), value("{…}", &["duty", "speed"]));
        assert_eq!(tree.expressions(), ["motor", "now"]);
        tree.toggle("motor");
        assert_eq!(
            tree.expressions(),
            ["motor", "motor.duty", "motor.speed", "now"]
        );
        assert_eq!(tree.missing(), ["motor.duty", "motor.speed", "now"]);

        tree.set("motor.duty".into(), value("1", &[]));
        tree.set("now".into(), value("7", &[]));
        tree.remember();
        tree.set("motor.duty".into(), value("2", &[]));
        let rows = tree.rows();
        let changed: Vec<_> = rows.iter().filter(|r| r.changed).collect();
        assert_eq!(changed.len(), 1);
        assert_eq!((changed[0].name.as_str(), changed[0].depth), ("duty", 1));
    }
}
