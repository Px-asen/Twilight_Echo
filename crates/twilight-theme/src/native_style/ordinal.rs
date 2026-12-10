//! An+B is defined over real element siblings, not texture/virtual-list slots.
//! Partial native projections may know neither end; negation must not turn an
//! unknown index into a positive author-style match.
use parcel_selectors::parser::{NthSelectorData, NthType};
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Ordinal {
    of_type: bool,
    end: bool,
    only: bool,
    a: i32,
    b: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Yes,
    No,
    Unknown,
}
impl From<bool> for Hit {
    fn from(v: bool) -> Self {
        if v { Self::Yes } else { Self::No }
    }
}
impl Hit {
    pub fn and(self, r: Self) -> Self {
        if self == Self::No || r == Self::No {
            Self::No
        } else if self == Self::Yes && r == Self::Yes {
            Self::Yes
        } else {
            Self::Unknown
        }
    }
    pub fn not(self) -> Self {
        match self {
            Self::Yes => Self::No,
            Self::No => Self::Yes,
            Self::Unknown => Self::Unknown,
        }
    }
    pub fn any(iter: impl Iterator<Item = Self>) -> Self {
        let mut result = Self::No;
        for v in iter {
            match v {
                Self::Yes => return v,
                Self::Unknown => result = v,
                Self::No => {}
            }
        }
        result
    }
}
impl Ordinal {
    pub fn new(c: &NthSelectorData) -> Result<Self, String> {
        if matches!(c.ty, NthType::Col | NthType::LastCol) {
            return Err("selector:column-position".into());
        }
        Ok(Self {
            of_type: c.ty.is_of_type(),
            end: c.ty.is_from_end(),
            only: c.ty.is_only(),
            a: c.a,
            b: c.b,
        })
    }
    pub fn test(self, e: &super::selector::Element) -> Hit {
        let Some((i, count)) = (if self.of_type {
            e.type_position
        } else {
            e.child_position
        }) else {
            return Hit::Unknown;
        };
        if self.only {
            return (count == 1).into();
        }
        let pos = if self.end { count - i + 1 } else { i };
        let delta = pos as i64 - i64::from(self.b);
        let a = i64::from(self.a);
        (if a == 0 {
            delta == 0
        } else {
            delta % a == 0 && delta / a >= 0
        })
        .into()
    }
}
