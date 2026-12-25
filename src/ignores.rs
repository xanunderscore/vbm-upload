use std::{collections::HashSet, hash::Hash, marker::PhantomData};

use serde::{Deserialize, Deserializer, de::Visitor};

#[derive(Debug, Default)]
pub struct Ignores {
    pub cfc: HashSet<u16>,
    pub oid: HashSet<u32>,
    pub name: HashSet<u32>,
}

struct IgnoreVisitor;

impl<'de> Visitor<'de> for IgnoreVisitor {
    type Value = Ignores;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("list of ignores")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: serde::de::MapAccess<'de>,
    {
        let mut i = Ignores::default();

        while let Some((key, value)) = map.next_entry::<String, toml::Table>()? {
            match &*key {
                "cfc" => {
                    i.cfc = value
                        .deserialize_map(FlatVisitor::default())
                        .map_err(serde::de::Error::custom)?
                }
                "oid" => {
                    i.oid = value
                        .deserialize_map(FlatVisitor::default())
                        .map_err(serde::de::Error::custom)?
                }
                "name" => {
                    i.name = value
                        .deserialize_map(FlatVisitor::default())
                        .map_err(serde::de::Error::custom)?
                }
                x => return Err(serde::de::Error::unknown_field(x, &["cfc", "oid", "name"])),
            }
        }

        Ok(i)
    }
}

#[derive(Default)]
struct FlatVisitor<T> {
    _val: PhantomData<*const T>,
}

impl<'de, T: Eq + Hash + Deserialize<'de>> Visitor<'de> for FlatVisitor<T> {
    type Value = HashSet<T>;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("table of tables")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: serde::de::MapAccess<'de>,
    {
        let mut hs = HashSet::<T>::new();

        while let Some((_, value)) = map.next_entry::<String, Vec<T>>()? {
            hs.extend(value);
        }

        Ok(hs)
    }
}

impl<'de> Deserialize<'de> for Ignores {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_map(IgnoreVisitor)
    }
}
