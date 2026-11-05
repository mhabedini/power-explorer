//! WMI queries returning loosely typed rows. Missing values read as empty or `None`,
//! because OEM firmware leaves many of these fields blank.

use std::collections::HashMap;
use wmi::{Variant, WMIConnection};

pub type Row = HashMap<String, Variant>;

pub struct Wmi(WMIConnection);

impl Wmi {
    pub fn cimv2() -> Option<Self> {
        Self::open("ROOT\\CIMV2")
    }

    pub fn open(namespace: &str) -> Option<Self> {
        WMIConnection::with_namespace_path(namespace).ok().map(Wmi)
    }

    pub fn query(&self, wql: &str) -> Vec<Row> {
        self.0.raw_query(wql).unwrap_or_default()
    }

    pub fn first(&self, wql: &str) -> Row {
        self.query(wql).into_iter().next().unwrap_or_default()
    }

    pub fn connection(&self) -> &WMIConnection {
        &self.0
    }
}

pub trait RowExt {
    fn text(&self, key: &str) -> String;
    fn num(&self, key: &str) -> Option<u64>;
    fn flag(&self, key: &str) -> bool;
    /// Strings stored as zero-terminated arrays of character codes (monitor names).
    fn char_array(&self, key: &str) -> String;
}

impl RowExt for Row {
    fn text(&self, key: &str) -> String {
        match self.get(key) {
            Some(Variant::String(s)) => s.trim().to_owned(),
            Some(v) => to_u64(v).map(|n| n.to_string()).unwrap_or_default(),
            None => String::new(),
        }
    }

    fn num(&self, key: &str) -> Option<u64> {
        self.get(key).and_then(to_u64)
    }

    fn flag(&self, key: &str) -> bool {
        matches!(self.get(key), Some(Variant::Bool(true)))
    }

    fn char_array(&self, key: &str) -> String {
        let Some(Variant::Array(items)) = self.get(key) else { return String::new() };
        items
            .iter()
            .filter_map(to_u64)
            .take_while(|&c| c != 0)
            .filter_map(|c| char::from_u32(c as u32))
            .collect::<String>()
            .trim()
            .to_owned()
    }
}

fn to_u64(v: &Variant) -> Option<u64> {
    match v {
        Variant::I1(n) => u64::try_from(*n).ok(),
        Variant::I2(n) => u64::try_from(*n).ok(),
        Variant::I4(n) => u64::try_from(*n).ok(),
        Variant::I8(n) => u64::try_from(*n).ok(),
        Variant::UI1(n) => Some(*n as u64),
        Variant::UI2(n) => Some(*n as u64),
        Variant::UI4(n) => Some(*n as u64),
        Variant::UI8(n) => Some(*n),
        Variant::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}
