//! Field-strict object reading shared by every format parser.
//!
//! A document object is consumed field by field; anything left over at
//! `finish()` is an `UnknownField` refusal, and anything absent that a
//! format requires is a `MissingField` refusal. Numeric getters refuse
//! negatives *by field role*: frame counts and durations report
//! `NegativeDuration`, other non-negative quantities report
//! `NegativeValue`.

use crate::error::CombatError;
use crate::json::Value;
use crate::model::MAX_ID_BYTES;

/// A consuming reader over one JSON object.
pub struct Obj {
    context: &'static str,
    entries: Vec<(String, Value)>,
    taken: Vec<bool>,
}

impl Obj {
    pub fn new(context: &'static str, value: &Value) -> Result<Obj, CombatError> {
        let entries = value.as_object().ok_or(CombatError::WrongType {
            context,
            field: "(object)",
            expected: "object",
        })?;
        Ok(Obj {
            context,
            entries: entries.to_vec(),
            taken: vec![false; entries.len()],
        })
    }

    /// Take a field's value, marking it consumed. `None` if absent.
    pub fn take(&mut self, field: &str) -> Option<Value> {
        let idx = self.entries.iter().position(|(k, _)| k == field)?;
        if self.taken[idx] {
            return None;
        }
        self.taken[idx] = true;
        Some(self.entries[idx].1.clone())
    }

    /// Verify the `format` header equals `expected`.
    pub fn check_format(&mut self, expected: &'static str) -> Result<(), CombatError> {
        let found = self.req_string("format")?;
        if found != expected {
            return Err(CombatError::WrongFormat { expected, found });
        }
        Ok(())
    }

    /// Refuse if any field was not consumed.
    pub fn finish(self) -> Result<(), CombatError> {
        for (i, (key, _)) in self.entries.iter().enumerate() {
            if !self.taken[i] {
                return Err(CombatError::UnknownField {
                    context: self.context,
                    field: key.clone(),
                });
            }
        }
        Ok(())
    }

    fn req(&mut self, field: &'static str) -> Result<Value, CombatError> {
        self.take(field).ok_or(CombatError::MissingField {
            context: self.context,
            field,
        })
    }

    pub fn req_string(&mut self, field: &'static str) -> Result<String, CombatError> {
        let value = self.req(field)?;
        value
            .as_str()
            .map(str::to_owned)
            .ok_or(CombatError::WrongType {
                context: self.context,
                field,
                expected: "string",
            })
    }

    pub fn opt_string(&mut self, field: &'static str) -> Result<Option<String>, CombatError> {
        match self.take(field) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_str()
                .map(|s| Some(s.to_owned()))
                .ok_or(CombatError::WrongType {
                    context: self.context,
                    field,
                    expected: "string or null",
                }),
        }
    }

    /// A required id string (non-empty, bounded length).
    pub fn req_id(&mut self, field: &'static str) -> Result<String, CombatError> {
        let id = self.req_string(field)?;
        check_id(self.context, field, &id)?;
        Ok(id)
    }

    pub fn opt_id(&mut self, field: &'static str) -> Result<Option<String>, CombatError> {
        match self.opt_string(field)? {
            None => Ok(None),
            Some(id) => {
                check_id(self.context, field, &id)?;
                Ok(Some(id))
            }
        }
    }

    pub fn req_bool(&mut self, field: &'static str) -> Result<bool, CombatError> {
        let value = self.req(field)?;
        value.as_bool().ok_or(CombatError::WrongType {
            context: self.context,
            field,
            expected: "boolean",
        })
    }

    fn req_int(&mut self, field: &'static str) -> Result<i64, CombatError> {
        let value = self.req(field)?;
        value.as_int().ok_or(CombatError::WrongType {
            context: self.context,
            field,
            expected: "integer",
        })
    }

    /// A required signed quantity that may legitimately be negative
    /// only within `min..=max` (damage values, milli fixed-point).
    pub fn req_i32_ranged(
        &mut self,
        field: &'static str,
        min: i64,
        max: i64,
    ) -> Result<i32, CombatError> {
        let n = self.req_int(field)?;
        if !(min..=max).contains(&n) {
            return Err(CombatError::ValueOutOfRange {
                field,
                value: n,
                min,
                max,
            });
        }
        i32::try_from(n).map_err(|_| CombatError::ValueOutOfRange {
            field,
            value: n,
            min,
            max,
        })
    }

    /// A required frame count / duration: negatives are refused as
    /// `NegativeDuration`.
    pub fn req_frames(&mut self, field: &'static str) -> Result<u32, CombatError> {
        let n = self.req_int(field)?;
        if n < 0 {
            return Err(CombatError::NegativeDuration { field, value: n });
        }
        u32::try_from(n).map_err(|_| CombatError::ValueOutOfRange {
            field,
            value: n,
            min: 0,
            max: i64::from(u32::MAX),
        })
    }

    /// A required non-negative quantity that is not a duration:
    /// negatives are refused as `NegativeValue`.
    pub fn req_count(&mut self, field: &'static str) -> Result<u32, CombatError> {
        let n = self.req_int(field)?;
        if n < 0 {
            return Err(CombatError::NegativeValue { field, value: n });
        }
        u32::try_from(n).map_err(|_| CombatError::ValueOutOfRange {
            field,
            value: n,
            min: 0,
            max: i64::from(u32::MAX),
        })
    }

    /// A required milli fixed-point value (any i32).
    pub fn req_milli(&mut self, field: &'static str) -> Result<crate::model::Milli, CombatError> {
        Ok(crate::model::Milli(self.req_i32_ranged(
            field,
            i64::from(i32::MIN),
            i64::from(i32::MAX),
        )?))
    }

    pub fn req_array(&mut self, field: &'static str) -> Result<Vec<Value>, CombatError> {
        let value = self.req(field)?;
        value
            .as_array()
            .map(<[Value]>::to_vec)
            .ok_or(CombatError::WrongType {
                context: self.context,
                field,
                expected: "array",
            })
    }

    pub fn opt_object(&mut self, field: &'static str) -> Result<Option<Value>, CombatError> {
        match self.take(field) {
            None | Some(Value::Null) => Ok(None),
            Some(v @ Value::Object(_)) => Ok(Some(v)),
            Some(_) => Err(CombatError::WrongType {
                context: self.context,
                field,
                expected: "object or null",
            }),
        }
    }

    pub fn req_object(&mut self, field: &'static str) -> Result<Value, CombatError> {
        let value = self.req(field)?;
        if value.as_object().is_none() {
            return Err(CombatError::WrongType {
                context: self.context,
                field,
                expected: "object",
            });
        }
        Ok(value)
    }

    /// A required string parsed against a closed enum vocabulary.
    pub fn req_enum<T>(
        &mut self,
        field: &'static str,
        parse: fn(&str) -> Option<T>,
    ) -> Result<T, CombatError> {
        let raw = self.req_string(field)?;
        parse(&raw).ok_or(CombatError::UnknownEnumValue { field, value: raw })
    }
}

fn check_id(context: &'static str, field: &'static str, id: &str) -> Result<(), CombatError> {
    if id.is_empty() {
        return Err(CombatError::WrongType {
            context,
            field,
            expected: "non-empty id string",
        });
    }
    if id.len() > MAX_ID_BYTES {
        return Err(CombatError::IdTooLong {
            field,
            bytes: id.len(),
        });
    }
    Ok(())
}
