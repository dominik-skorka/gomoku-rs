//! One description per setting, read by everything that handles settings.
//!
//! A settings struct lists its fields once ([`Settings::FIELDS`]): name,
//! limits, description and where the value is stored. Reading a
//! `gomoku.toml` table, writing the settings as JSON and the JSON Schema of
//! the REST API all work through that list, so a limit exists in one place.
//! The lists themselves are in [`crate::settings`].

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use gomoku_core::settings::{lax_bool, lax_f64, lax_usize};
use serde_json::{Map, Value as Json, json};
use toml::{Table, Value};

use crate::error::BrainError;
use crate::registry::NOT_PORTED;

/// A settings struct described field by field.
pub(crate) trait Settings: Copy + Default + 'static {
    /// The schema's title: the name of Python's class.
    const TITLE: &'static str;
    /// The schema's description: the docstring of Python's class.
    const DESCRIPTION: &'static str;
    /// Every setting, in Python's field order.
    const FIELDS: &'static [Field<Self>];
}

/// One setting of `S`.
pub(crate) struct Field<S> {
    name: &'static str,
    description: Option<&'static str>,
    server_only: bool,
    kind: Kind<S>,
}

/// What a setting holds, and where: the functions return its place in `S`.
enum Kind<S> {
    Int(RangeInclusive<i64>, fn(&mut S) -> &mut dyn Integer),
    Float(RangeInclusive<f64>, fn(&mut S) -> &mut f64),
    Bool(fn(&mut S) -> &mut bool),
    Name(fn(&mut S) -> &mut dyn Named),
    /// A path of a feature not ported yet: only `""` is accepted, so it is
    /// not stored.
    NotPortedPath,
    Table(fn(&mut S) -> &mut dyn Nested),
}

impl<S> Field<S> {
    const fn new(name: &'static str, kind: Kind<S>) -> Self {
        Self {
            name,
            description: None,
            server_only: false,
            kind,
        }
    }

    /// An integer within `range`.
    pub(crate) const fn int(
        name: &'static str,
        range: RangeInclusive<i64>,
        slot: fn(&mut S) -> &mut dyn Integer,
    ) -> Self {
        Self::new(name, Kind::Int(range, slot))
    }

    /// A number within `range`.
    pub(crate) const fn float(
        name: &'static str,
        range: RangeInclusive<f64>,
        slot: fn(&mut S) -> &mut f64,
    ) -> Self {
        Self::new(name, Kind::Float(range, slot))
    }

    /// A switch.
    pub(crate) const fn bool(name: &'static str, slot: fn(&mut S) -> &mut bool) -> Self {
        Self::new(name, Kind::Bool(slot))
    }

    /// One of several names.
    pub(crate) const fn name(name: &'static str, slot: fn(&mut S) -> &mut dyn Named) -> Self {
        Self::new(name, Kind::Name(slot))
    }

    /// A file path of a feature not ported yet.
    pub(crate) const fn not_ported_path(name: &'static str) -> Self {
        Self::new(name, Kind::NotPortedPath)
    }

    /// A nested table.
    pub(crate) const fn table(name: &'static str, slot: fn(&mut S) -> &mut dyn Nested) -> Self {
        Self::new(name, Kind::Table(slot))
    }

    /// With the text that the schema shows.
    pub(crate) const fn describe(mut self, description: &'static str) -> Self {
        self.description = Some(description);
        self
    }

    /// Marked as a setting that only the server's `gomoku.toml` may choose:
    /// the REST API neither shows it nor lets a request change it.
    pub(crate) const fn server_only(mut self) -> Self {
        self.server_only = true;
        self
    }
}

/// A place for an integer setting.
pub(crate) trait Integer {
    fn get(&self) -> Json;
    /// Stores `value`; `false` if the type cannot hold it.
    fn set(&mut self, value: i64) -> bool;
}

macro_rules! integers {
    ($($int:ty),*) => {$(
        impl Integer for $int {
            fn get(&self) -> Json {
                (*self).into()
            }

            fn set(&mut self, value: i64) -> bool {
                <$int>::try_from(value).map(|value| *self = value).is_ok()
            }
        }
    )*};
}
integers!(u8, u32, usize, i64);

/// A setting that holds one of several names.
pub(crate) trait Named {
    fn get(&self) -> &'static str;
    /// Stores the value called `name`. `invalid` makes the error for a
    /// setting with a fixed set of names.
    fn set(
        &mut self,
        name: &str,
        invalid: &dyn Fn(&'static str) -> BrainError,
    ) -> Result<(), BrainError>;
    fn schema(&self) -> NameSchema;
}

/// How the schema describes the names a setting accepts.
pub(crate) enum NameSchema {
    /// A pattern that lists them.
    Pattern(&'static str),
    /// A shared definition for names that Python looks up in a registry:
    /// any string.
    Registry(&'static str),
}

/// A nested settings table that may be absent (`Option`), whatever its type.
pub(crate) trait Nested {
    /// Replaces the settings by the defaults with `table` written over them.
    fn read(
        &mut self,
        prefix: &str,
        table: &Table,
        not_ported: &mut Option<BrainError>,
    ) -> Result<(), BrainError>;
    /// The settings, or null for an absent table.
    fn json(&self) -> Json;
    /// Adds the table's definition, and those it needs, to `definitions`.
    /// Returns the schema keys that refer to it.
    fn schema(&self, definitions: &mut Definitions) -> Vec<(&'static str, Json)>;
    fn names(&self, path: &[&str]) -> Option<Vec<&'static str>>;
    fn server_only(&self, path: &mut Vec<&'static str>, found: &mut Vec<Vec<&'static str>>);
}

/// The schema's `$defs`, sorted by name as pydantic writes them.
type Definitions = BTreeMap<&'static str, Json>;

impl<S: Settings> Nested for S {
    fn read(
        &mut self,
        prefix: &str,
        table: &Table,
        not_ported: &mut Option<BrainError>,
    ) -> Result<(), BrainError> {
        *self = read_fields(prefix, table, not_ported)?;
        Ok(())
    }

    fn json(&self) -> Json {
        Json::Object(to_json(self))
    }

    fn schema(&self, definitions: &mut Definitions) -> Vec<(&'static str, Json)> {
        let definition = object_schema::<S>(S::TITLE, S::DESCRIPTION, definitions);
        definitions.insert(S::TITLE, sorted(definition));
        vec![reference(S::TITLE)]
    }

    fn names(&self, path: &[&str]) -> Option<Vec<&'static str>> {
        names::<S>(path)
    }

    fn server_only(&self, path: &mut Vec<&'static str>, found: &mut Vec<Vec<&'static str>>) {
        let mut settings = *self;
        for field in S::FIELDS {
            path.push(field.name);
            if field.server_only {
                found.push(path.clone());
            } else if let Kind::Table(slot) = &field.kind {
                slot(&mut settings).server_only(path, found);
            }
            path.pop();
        }
    }
}

impl<S: Settings> Nested for Option<S> {
    fn read(
        &mut self,
        prefix: &str,
        table: &Table,
        not_ported: &mut Option<BrainError>,
    ) -> Result<(), BrainError> {
        self.insert(S::default()).read(prefix, table, not_ported)
    }

    fn json(&self) -> Json {
        self.as_ref().map_or(Json::Null, Nested::json)
    }

    fn schema(&self, definitions: &mut Definitions) -> Vec<(&'static str, Json)> {
        let table = sorted(S::default().schema(definitions));
        vec![
            ("anyOf", json!([table, {"type": "null"}])),
            ("default", Json::Null),
        ]
    }

    fn names(&self, path: &[&str]) -> Option<Vec<&'static str>> {
        names::<S>(path)
    }

    fn server_only(&self, path: &mut Vec<&'static str>, found: &mut Vec<Vec<&'static str>>) {
        S::default().server_only(path, found);
    }
}

/// The settings in `table`, checked like pydantic: every key must be a
/// setting, every value valid. A set path of a feature not ported yet is an
/// error only when everything else is valid.
///
/// # Errors
///
/// The first error in the table's order; `prefix` names the table.
pub(crate) fn read<S: Settings>(prefix: &str, table: &Table) -> Result<S, BrainError> {
    let mut not_ported = None;
    let settings = read_fields(prefix, table, &mut not_ported)?;
    not_ported.map_or(Ok(settings), Err)
}

fn read_fields<S: Settings>(
    prefix: &str,
    table: &Table,
    not_ported: &mut Option<BrainError>,
) -> Result<S, BrainError> {
    let mut settings = S::default();
    for (key, value) in table {
        let field = S::FIELDS
            .iter()
            .find(|field| field.name == key)
            .ok_or_else(|| invalid(prefix, key, "unknown setting"))?;
        let invalid = |reason: &str| invalid(prefix, key, reason);
        let text = || value.as_str().ok_or_else(|| invalid("expected a string"));
        match &field.kind {
            Kind::Int(range, slot) => {
                let number = integer(value).ok_or_else(|| invalid("expected an integer"))?;
                let stored = i64::try_from(number)
                    .is_ok_and(|n| range.contains(&n) && slot(&mut settings).set(n));
                if !stored {
                    return Err(invalid(&limits(range)));
                }
            }
            Kind::Float(range, slot) => {
                let number = lax_f64(value).ok_or_else(|| invalid("expected a number"))?;
                if !range.contains(&number) {
                    return Err(invalid(&limits(range)));
                }
                *slot(&mut settings) = number;
            }
            Kind::Bool(slot) => {
                *slot(&mut settings) =
                    lax_bool(value).ok_or_else(|| invalid("expected a boolean"))?;
            }
            Kind::Name(slot) => slot(&mut settings).set(text()?, &|reason| invalid(reason))?,
            Kind::NotPortedPath => {
                if !text()?.is_empty() {
                    *not_ported = Some(invalid(NOT_PORTED));
                }
            }
            Kind::Table(slot) => {
                let nested = value
                    .as_table()
                    .ok_or_else(|| invalid("expected a table"))?;
                slot(&mut settings).read(&format!("{prefix}.{key}"), nested, not_ported)?;
            }
        }
    }
    Ok(settings)
}

/// An integer read like pydantic's lax int, which also takes a boolean:
/// `true` is 1.
fn integer(value: &Value) -> Option<usize> {
    match value {
        Value::Boolean(b) => Some(usize::from(*b)),
        other => lax_usize(other),
    }
}

fn limits<T: std::fmt::Display>(range: &RangeInclusive<T>) -> String {
    format!("must be {}-{}", range.start(), range.end())
}

fn invalid(prefix: &str, key: &str, reason: &str) -> BrainError {
    BrainError::InvalidSetting {
        field: format!("{prefix}.{key}"),
        reason: reason.to_owned(),
    }
}

/// Every setting in field order, as Python's `model_dump()`.
pub(crate) fn to_json<S: Settings>(settings: &S) -> Map<String, Json> {
    let mut settings = *settings;
    S::FIELDS
        .iter()
        .map(|field| (field.name.to_owned(), field.json(&mut settings)))
        .collect()
}

impl<S: Settings> Field<S> {
    fn json(&self, settings: &mut S) -> Json {
        match &self.kind {
            Kind::Int(_, slot) => slot(settings).get(),
            Kind::Float(_, slot) => (*slot(settings)).into(),
            Kind::Bool(slot) => (*slot(settings)).into(),
            Kind::Name(slot) => slot(settings).get().into(),
            Kind::NotPortedPath => "".into(),
            Kind::Table(slot) => slot(settings).json(),
        }
    }

    fn schema(&self, defaults: &mut S, definitions: &mut Definitions) -> Json {
        let mut keys: Vec<(&str, Json)> = match &self.kind {
            Kind::Table(slot) => slot(defaults).schema(definitions),
            _ => vec![("default", self.json(defaults))],
        };
        match &self.kind {
            Kind::Int(range, _) => keys.extend([
                ("type", "integer".into()),
                ("minimum", (*range.start()).into()),
                ("maximum", (*range.end()).into()),
            ]),
            Kind::Float(range, _) => keys.extend([
                ("type", "number".into()),
                ("minimum", (*range.start()).into()),
                ("maximum", (*range.end()).into()),
            ]),
            Kind::Bool(_) => keys.push(("type", "boolean".into())),
            Kind::NotPortedPath => keys.push(("type", "string".into())),
            Kind::Name(slot) => match slot(defaults).schema() {
                NameSchema::Pattern(pattern) => {
                    keys.extend([("type", "string".into()), ("pattern", pattern.into())]);
                }
                NameSchema::Registry(definition) => {
                    definitions.insert(definition, json!({"type": "string"}));
                    keys.push(reference(definition));
                }
            },
            Kind::Table(_) => {}
        }
        // Like pydantic: a reference has the title of what it refers to.
        if keys.iter().any(|(key, _)| *key == "type") {
            keys.push(("title", title(self.name).into()));
        }
        keys.extend(self.description.map(|text| ("description", text.into())));
        sorted(keys)
    }
}

/// The JSON Schema of `S` as pydantic writes it, without the server-only
/// settings.
pub(crate) fn schema<S: Settings>(title: &str, description: &str) -> Json {
    let mut definitions = Definitions::new();
    let mut keys = object_schema::<S>(title, description, &mut definitions);
    if !definitions.is_empty() {
        keys.push(("$defs", sorted(definitions)));
    }
    sorted(keys)
}

fn object_schema<S: Settings>(
    title: &str,
    description: &str,
    definitions: &mut Definitions,
) -> Vec<(&'static str, Json)> {
    let mut defaults = S::default();
    let properties: Map<String, Json> = S::FIELDS
        .iter()
        .filter(|field| !field.server_only)
        .map(|field| {
            let schema = field.schema(&mut defaults, definitions);
            (field.name.to_owned(), schema)
        })
        .collect();
    vec![
        ("additionalProperties", false.into()),
        ("description", description.into()),
        ("properties", properties.into()),
        ("title", title.into()),
        ("type", "object".into()),
    ]
}

fn reference(definition: &str) -> (&'static str, Json) {
    ("$ref", format!("#/$defs/{definition}").into())
}

/// An object with its keys sorted, as pydantic sorts them.
fn sorted<'k>(keys: impl IntoIterator<Item = (&'k str, Json)>) -> Json {
    let keys: BTreeMap<&str, Json> = keys.into_iter().collect();
    keys.into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect::<Map<_, _>>()
        .into()
}

/// pydantic's title of a field: `qs_vcf_depth` is "Qs Vcf Depth".
fn title(name: &str) -> String {
    let words = name.split('_').map(|word| {
        let (first, rest) = word.split_at(word.len().min(1));
        first.to_uppercase() + rest
    });
    words.collect::<Vec<_>>().join(" ")
}

/// The settings of the table at `path`, or `None` where `path` is a single
/// value or nothing.
pub(crate) fn names<S: Settings>(path: &[&str]) -> Option<Vec<&'static str>> {
    let Some((first, rest)) = path.split_first() else {
        return Some(S::FIELDS.iter().map(|field| field.name).collect());
    };
    let field = S::FIELDS.iter().find(|field| field.name == *first)?;
    match &field.kind {
        Kind::Table(slot) => slot(&mut S::default()).names(rest),
        _ => None,
    }
}

/// The paths of the settings that only the server may choose.
pub(crate) fn server_only<S: Settings>() -> Vec<Vec<&'static str>> {
    let mut found = Vec::new();
    S::default().server_only(&mut Vec::new(), &mut found);
    found
}
