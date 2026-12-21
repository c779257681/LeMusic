use std::env;

use lemusic_core::LeMusicCore;
use lemusic_domain::{AppCommand, CoreEvent};
use lemusic_platform_win::create_windows_adapters;

/// Headless CLI shell proving lemusic-core is 100% decoupled from Tauri/UI
#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();
    let args: Vec<String> = env::args().collect();

    let (adapters, _media) = create_windows_adapters();
    let core = LeMusicCore::new(adapters).expect("初始化 lemusic-core 失败");
    core.start_background_tasks();

    match args.get(1).map(|s| s.as_str()) {
        Some("search") => {
            let kw = args[2..].join(" ");
            match core.search_or_parse_input(&kw, true, "totalrank", 1).await {
                Ok(tracks) => {
                    for (i, t) in tracks.iter().take(10).enumerate() {
                        println!(
                            "{}. [{}] {} - {} ({}s)",
                            i + 1,
                            t.bvid.as_deref().unwrap_or("-"),
                            t.title,
                            t.artist,
                            t.total_dur_ms / 1000
                        );
                    }
                }
                Err(e) => eprintln!("搜索失败: {e}"),
            }
        }
        Some("play") => {
            let input = args.get(2).cloned().unwrap_or_default();
            let tracks = core
                .search_or_parse_input(&input, true, "totalrank", 1)
                .await
                .expect("解析 BV/关键词失败");
            if let Some(first) = tracks.first().cloned() {
                println!(
                    "开始播放: {} - {} ({})",
                    first.title,
                    first.artist,
                    first.bvid.as_deref().unwrap_or("-")
                );
                let mut rx = core.subscribe();
                core.execute(AppCommand::PlayTrack {
                    track: first,
                    replace_queue: Some(tracks),
                })
                .await
                .expect("播放失败");

                while let Ok(ev) = rx.recv().await {
                    if let CoreEvent::RecognitionCompleted { result, .. } = ev {
                        println!(
                            "端侧自动识别完成 ({:?}): 歌名={} | 歌手={} | 片段数={}",
                            result.method,
                            result.cleaned_title,
                            result.cleaned_artist,
                            result.segments.len()
                        );
                    }
                }
            }
        }
        Some("ranking") => {
            let rid = args.get(2).and_then(|s| s.parse::<u32>().ok()).unwrap_or(3);
            match core.get_music_ranking(rid).await {
                Ok(tracks) => {
                    println!("音乐馆 rid={rid} 共加载 {} 首:", tracks.len());
                    for (i, t) in tracks.iter().take(6).enumerate() {
                        println!(
                            "  {}. [{}] {} - {} ({}s)",
                            i + 1,
                            t.bvid.as_deref().unwrap_or("-"),
                            t.title,
                            t.artist,
                            t.total_dur_ms / 1000
                        );
                    }
                }
                Err(e) => eprintln!("加载榜单失败: {e}"),
            }
        }
        Some("recommend") => match core.get_daily_recommendations(10, None).await {
            Ok(recs) => {
                println!("今日推荐共加载 {} 首:", recs.len());
                for (i, r) in recs.iter().take(6).enumerate() {
                    println!(
                        "  {}. [{}] {} - {} ({})",
                        i + 1,
                        r.track.bvid.as_deref().unwrap_or("-"),
                        r.track.title,
                        r.track.artist,
                        r.reason
                    );
                }
            }
            Err(e) => eprintln!("加载推荐失败: {e}"),
        },
        _ => {
            println!("LeMusic Headless CLI (验证核心与界面 100% 松耦合)");
            println!("用法:");
            println!("  lemusic-cli search <关键词或BV号>");
            println!("  lemusic-cli play <BV号或B站链接>");
        }
    }
}
