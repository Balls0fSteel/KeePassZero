//! Database-level custom data (`Meta/CustomData`): the place other apps and extensions keep
//! their settings (the browser associations, for one). Items are read and written by key;
//! every other item, attribute and unknown element is left as it is.

use kpz_kdbx::secret::Text;

use crate::model::{CustomData, CustomDataItem};
use crate::time::{Time, Timestamp};
use crate::tree::storable;
use crate::vault::Vault;

impl Vault {
    /// The value of database custom-data item `key`.
    pub fn database_custom_data(&self, key: &str) -> Option<&str> {
        self.meta().custom_data.as_ref()?.get(key)
    }

    /// Keys of the database custom-data items that start with `prefix`, in document order.
    pub fn database_custom_keys(&self, prefix: &str) -> Vec<String> {
        self.meta()
            .custom_data
            .as_ref()
            .map(|d| {
                d.items
                    .iter()
                    .filter(|i| i.key.starts_with(prefix))
                    .map(|i| i.key.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Set (`Some`) or remove (`None`) database custom-data item `key`. Other items are
    /// untouched; the item's modification time is set to `now`. Returns whether anything
    /// changed (setting the value an item already has changes nothing).
    pub fn set_database_custom_data(&mut self, key: &str, value: Option<&str>, now: Timestamp) -> bool {
        let key = storable(key.to_owned());
        let value = value.map(|v| storable(v.to_owned()));
        let meta = self.meta_mut();
        match value.as_deref() {
            Some(v) => {
                let data = meta.custom_data.get_or_insert_with(CustomData::default);
                if let Some(item) = data.items.iter_mut().find(|i| i.key == key) {
                    if item.value.as_deref() == Some(v) {
                        return false;
                    }
                    item.value = Some(Text::new(v.to_owned()));
                    item.last_modification_time = Some(Time::kdbx4(now));
                } else {
                    data.items.push(CustomDataItem {
                        key: key.to_owned(),
                        value: Some(Text::new(v.to_owned())),
                        last_modification_time: Some(Time::kdbx4(now)),
                        ..CustomDataItem::default()
                    });
                }
                true
            }
            None => {
                let Some(data) = meta.custom_data.as_mut() else {
                    return false;
                };
                let before = data.items.len();
                data.items.retain(|i| i.key != key);
                data.items.len() != before
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::edit_tests::new_vault;
    use crate::time::Timestamp;

    #[test]
    fn set_get_replace_remove_and_keep_others() {
        let mut v = new_vault();
        let t = Timestamp(63_800_000_100);
        assert!(v.set_database_custom_data("A", Some("1"), t));
        assert!(v.set_database_custom_data("B_x", Some("2"), t));
        assert!(!v.set_database_custom_data("A", Some("1"), t));
        assert!(v.set_database_custom_data("A", Some("3"), t));
        assert_eq!(v.database_custom_data("A"), Some("3"));
        assert_eq!(v.database_custom_data("B_x"), Some("2"));
        assert_eq!(v.database_custom_keys("B_"), vec!["B_x".to_owned()]);
        assert!(v.set_database_custom_data("A", None, t));
        assert!(!v.set_database_custom_data("A", None, t));
        assert_eq!(v.database_custom_data("A"), None);
        assert_eq!(v.database_custom_data("B_x"), Some("2"));
    }
}
