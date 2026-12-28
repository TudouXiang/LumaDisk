use super::*;
use crate::index::{DIR, Entry, push_name};
use std::hint::black_box;
use std::time::Instant;

fn synthetic(count: Id) -> Index {
    let mut index = Index {
        nodes: Vec::with_capacity(count as usize + 1),
        names: Vec::with_capacity(count as usize * 24),
        roots: Vec::new(),
        stats: Default::default(),
    };
    index.nodes.push(Entry {
        flags: DIR,
        first: 1,
        count,
        ..Default::default()
    });
    for id in 1..=count {
        let category = ["项目", "照片", "备份", "课程"][(id % 4) as usize];
        let name = format!("{category}-RAW-{id:07}.DAT");
        let mut e = Entry {
            size: (id.wrapping_mul(0x9e37_79b9) >> 12) as u64,
            allocated: (id % 7) as u64,
            mtime_ns: (id % 3) as u64 * 1_000_000_000,
            atime: id % 13,
            ..Default::default()
        };
        push_name(&mut index.names, name.as_ref(), &mut e).unwrap();
        index.nodes.push(e);
    }
    index
}

#[test]
fn bounded_results_are_the_exact_prefix_for_every_order_and_tie_break() {
    let index = synthetic(1100);
    for sort in [Sort::Name, Sort::Size, Sort::Modified, Sort::Accessed] {
        for ascending in [false, true] {
            let q = Query {
                ascending,
                sort,
                space: Space::Allocated,
                ..Default::default()
            };
            let expected = index.query(&q).unwrap();
            for n in [0, 1, 80, 512, 1024, 1100, 2048] {
                let (rows, total) = index.query_prefix(&q, n).unwrap();
                assert_eq!(total, 1100);
                assert_eq!(rows, &expected[..n.min(1100)]);
            }
        }
    }
}

#[test]
fn native_name_matching_handles_mixed_scripts_and_case() {
    let index = synthetic(800);
    for (needle, expected) in [
        ("备份", 200),
        ("照片-raw", 200),
        ("RAW-0000001", 1),
        ("0000000", 0),
        ("课程-RAW-0000003.dat", 1),
        ("不存在", 0),
        ("", 800),
    ] {
        let q = Query {
            text: needle.into(),
            ..Default::default()
        };
        let (items, total) = index.query_prefix(&q, 80).unwrap();
        assert_eq!(total, expected);
        assert_eq!(items.len(), 80.min(expected));
    }
    assert!(NameFilter::new("été").matches(OsStr::new("Photo ÉTÉ.raw")));
    assert!(NameFilter::new("фото").matches(OsStr::new("ФОТО.png")));
}

/// No filesystem or GUI latency. Alternate the full and prefix paths to
/// limit ordering bias and verify that both return the same leading rows.
#[test]
#[ignore = "manual release benchmark: synthetic million-row index"]
fn million_row_query_benchmark() {
    let index = synthetic(1_000_000);
    for (name, text) in [("all", ""), ("Chinese", "照片")] {
        let query = Query {
            text: text.into(),
            ..Default::default()
        };
        let mut full_ms = Vec::new();
        let mut prefix_ms = Vec::new();
        let mut total = 0;
        for pass in 0..=5 {
            let mut head = None;
            for prefix in [pass % 2 == 1, pass % 2 != 1] {
                let start = Instant::now();
                let (rows, count) = index
                    .query_prefix(black_box(&query), if prefix { 512 } else { usize::MAX })
                    .unwrap();
                let elapsed = start.elapsed().as_secs_f64() * 1000.0;
                if pass != 0 {
                    if prefix {
                        prefix_ms.push(elapsed)
                    } else {
                        full_ms.push(elapsed)
                    }
                }
                total = count;
                let sample = (rows[..512].to_vec(), count);
                if let Some(expected) = &head {
                    assert_eq!(&sample, expected);
                }
                head = Some(sample);
            }
        }
        println!(
            "{}",
            serde_json::json!({
                "query":name, "total": total, "limit": 512,
                "fullSortMs":full_ms, "prefixMs":prefix_ms
            })
        );
    }
}
