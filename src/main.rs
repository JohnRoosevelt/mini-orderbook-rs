use std::{collections::BTreeMap, dbg};

fn main() {
    let mut bm = BTreeMap::new();
    bm.insert(2, 'a');
    bm.insert(1, 'b');
    for (k, v) in bm.iter() {
        println!("{}: {}", k, v);
    }

    dbg!(&bm);
    bm.first_key_value()
        .map(|(k, v)| println!("first: {}: {}", k, v));
}
