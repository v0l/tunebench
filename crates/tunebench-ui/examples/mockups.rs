use std::path::{Path, PathBuf};
use std::sync::Arc;

use glass_bench::render::image_out::write_png;
use glass_bench::{Gpu, Renderer, Skin, Theme};
use tunebench_core::feed::parse_feed;
use tunebench_core::import::ImportedChannel;
use tunebench_core::store::Store;
use tunebench_ui::mockups::{Data, Item, LAYOUTS, paint};

const USAGE: &str = "usage: mockups <thumbnail dir> <out dir> <feed.xml>...";

pub const SIZES: [(f32, f32); 2] = [(1280.0, 800.0), (390.0, 844.0)];

fn thumb(r: &mut Renderer, dir: &Path, id: &str) -> Option<(glass_bench::TextureId, (u32, u32))> {
    let img = image::open(dir.join(format!("{id}.jpg"))).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some((r.create_texture(w, h, img.as_raw()), (w, h)))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(thumbs), Some(out), feeds) = (args.first(), args.get(1), args.get(2..).unwrap_or(&[])) else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    if feeds.is_empty() {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let scratch = std::env::temp_dir().join(format!("tunebench-mockups-{}", std::process::id()));
    let store = Store::open(&scratch.join("mock.db")).unwrap();
    for f in feeds {
        let feed = parse_feed(&std::fs::read_to_string(f).unwrap()).unwrap();
        let id = feed.channel_id.clone().unwrap();
        store
            .import_channels(
                &[ImportedChannel {
                    id: id.clone(),
                    title: feed.title.clone().unwrap_or_default(),
                    handle: None,
                }],
                0,
            )
            .unwrap();
        store.apply_feed(&id, &feed, 0).unwrap();
    }
    let queue = store.queue().unwrap();
    if let Some(first) = queue.first() {
        store.set_duration(&first.video_id, 296_000).unwrap();
        store.toggle_like(&first.video_id, 1).unwrap();
    }
    for t in queue.iter().skip(3).step_by(4) {
        store.toggle_like(&t.video_id, t.published_ms).unwrap();
    }
    let mut r = Renderer::new(Arc::new(Gpu::headless().unwrap())).unwrap();
    let queue = store.queue().unwrap();
    let liked = store.liked().unwrap();
    let report = store.report().unwrap();
    let items: Vec<Item> = queue
        .iter()
        .take(14)
        .map(|t| Item {
            title: t.title.clone(),
            channel: t.author.clone(),
            published_ms: t.published_ms,
            duration_s: t.duration_ms.map(|d| (d / 1000) as u64),
            thumb: thumb(&mut r, Path::new(thumbs), &t.video_id),
            liked: t.liked_ms.is_some(),
        })
        .collect();
    let now_ms = queue.iter().map(|t| t.published_ms).max().unwrap_or(0) + 3_600_000;
    let data = Data {
        items,
        unheard: report.unheard,
        liked: liked.len(),
        now_ms,
        position_s: 83,
    };
    let skin = Skin::new(Theme::cinema());
    for layout in LAYOUTS {
        for (w, h) in SIZES {
            let p = paint(&mut r, &skin, &data, layout, w, h);
            r.render(&p).unwrap();
            let (pw, ph, rgba) = r.read_rgba().unwrap();
            let path = out.join(format!("{}-{}x{}.png", layout.name(), w as u32, h as u32));
            write_png(&path, pw, ph, &rgba).unwrap();
            println!("{}", path.display());
        }
    }
    drop(store);
    let _ = std::fs::remove_dir_all(&scratch);
}
