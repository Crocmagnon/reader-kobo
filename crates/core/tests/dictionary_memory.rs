// Its own binary: the counting allocator sees the whole process, so there is only one test here.

use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Write;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use plato_core::dictionary::load_dictionary_from_file;

struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn grow(size: usize) {
    PEAK.fetch_max(LIVE.fetch_add(size, SeqCst) + size, SeqCst);
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        grow(layout.size());
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), SeqCst);
        System.dealloc(ptr, layout)
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // Counted as a copy: both blocks may be resident at once.
        grow(new_size);
        LIVE.fetch_sub(layout.size(), SeqCst);
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const WORDS: usize = 300_000;

#[test]
fn a_big_index_stays_compact_in_memory() {
    let mut index = String::from("00-database-short\tA\tB\n");
    for i in 0..WORDS {
        // One headword in five is changed by normalization, as in the real indexes.
        let word = if i % 5 == 0 { "Porte-Mot" } else { "motcourt" };
        writeln!(index, "{word} {i:06}\tBAAA\tB").unwrap();
    }

    let dir = std::env::temp_dir().join(format!("plato-dictionary-memory-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let index_path = dir.join("big.index");
    let content_path = dir.join("big.dict");
    std::fs::write(&index_path, index).unwrap();
    std::fs::write(&content_path, "x".repeat(262_145)).unwrap();

    let baseline = LIVE.load(SeqCst);
    PEAK.store(baseline, SeqCst);
    let mut dictionary = load_dictionary_from_file(&content_path, &index_path).unwrap();
    assert_eq!(
        dictionary.lookup("portemot 000005", false).unwrap()[0][0],
        "Porte-Mot 000005"
    );
    let peak = (PEAK.load(SeqCst) - baseline) / WORDS;
    let retained = (LIVE.load(SeqCst) - baseline) / WORDS;

    std::fs::remove_dir_all(&dir).unwrap();
    println!("bytes per entry: {peak} at peak, {retained} retained");
    assert!(peak < 110, "{peak} bytes per entry at peak");
    assert!(retained < 55, "{retained} bytes per entry retained");
}
