//! Alloy 探针：模拟客户端连服务器，走完整条进服链路，并把收到的帧存成抓包证据。
//!
//! 用法：
//! ```text
//! # 只查状态
//! alloy-probe --addr 127.0.0.1:25565 --status
//!
//! # 完整进服 + 导出抓包
//! alloy-probe --addr 127.0.0.1:25565 --name AlloyProbe --out ./capture
//! ```

use std::time::Duration;

use alloy_net::ProbeClient;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut addr = "127.0.0.1:25565".to_string();
    let mut name = "AlloyProbe".to_string();
    let mut status_only = false;
    let mut out: Option<String> = None;
    let mut idle_ms = 3000u64;
    let mut max_ms = 25000u64;
    let mut walk_to: Option<(f64, f64, f64)> = None;
    let mut say: Option<String> = None;
    let mut break_at: Option<(i32, i32, i32)> = None;
    let mut place_at: Option<(i32, i32, i32)> = None;
    let mut place_face = "up".to_string();

    let mut i = 0;
    while i < args.len() {
        match (args[i].as_str(), args.get(i + 1).cloned()) {
            ("--addr", Some(v)) => {
                addr = v;
                i += 2;
            }
            ("--name", Some(v)) => {
                name = v;
                i += 2;
            }
            ("--out", Some(v)) => {
                out = Some(v);
                i += 2;
            }
            ("--idle-ms", Some(v)) => {
                idle_ms = v.parse().unwrap_or(3000);
                i += 2;
            }
            ("--max-duration-ms", Some(v)) => {
                max_ms = v.parse().unwrap_or(25000);
                i += 2;
            }
            ("--walk-to", Some(v)) => {
                let parts: Vec<f64> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
                if parts.len() == 3 {
                    walk_to = Some((parts[0], parts[1], parts[2]));
                }
                i += 2;
            }
            ("--say", Some(v)) => {
                say = Some(v);
                i += 2;
            }
            ("--break", Some(v)) => {
                let parts: Vec<i32> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
                if parts.len() == 3 {
                    break_at = Some((parts[0], parts[1], parts[2]));
                }
                i += 2;
            }
            ("--place", Some(v)) => {
                let parts: Vec<i32> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
                if parts.len() == 3 {
                    place_at = Some((parts[0], parts[1], parts[2]));
                }
                i += 2;
            }
            ("--face", Some(v)) => {
                place_face = v.to_ascii_lowercase();
                i += 2;
            }
            ("--status", _) => {
                status_only = true;
                i += 1;
            }
            ("--help" | "-h", _) => {
                println!(
                    "用法: alloy-probe [--addr HOST:PORT] [--name NAME] [--status] [--out DIR] \
                     [--idle-ms N] [--max-duration-ms N] [--walk-to X,Y,Z] [--say TEXT] \
                     [--break X,Y,Z] [--place X,Y,Z] [--face up|down|north|south|west|east]"
                );
                return;
            }
            _ => i += 1,
        }
    }

    println!("[probe] 连接 {addr}");

    if status_only {
        match ProbeClient::connect(&addr) {
            Ok(mut client) => match client.status() {
                Ok((json, ms)) => {
                    println!("[probe] status OK（{ms} ms）");
                    println!("{json}");
                }
                Err(e) => {
                    eprintln!("[probe] status 失败：{e}");
                    std::process::exit(1);
                }
            },
            Err(e) => {
                eprintln!("[probe] 连接失败：{e}");
                std::process::exit(1);
            }
        }
        return;
    }

    let mut client = match ProbeClient::connect(&addr) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[probe] 连接失败：{e}");
            std::process::exit(1);
        }
    };
    if let Some(pos) = walk_to {
        client.walk_to(pos);
    }
    if let Some(msg) = say {
        client.say(msg);
    }
    if let Some((x, y, z)) = break_at {
        client.break_block(alloy_core::BlockPos::new(x, y, z));
    }
    if let Some((x, y, z)) = place_at {
        client.place_block(alloy_core::BlockPos::new(x, y, z), parse_face(&place_face));
    }

    let report = match client.join(&name, Duration::from_millis(idle_ms), Duration::from_millis(max_ms)) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[probe] 进服失败：{e}");
            std::process::exit(1);
        }
    };

    println!("[probe] 是否进服: {}", if report.joined { "是" } else { "否" });
    if let Some(uuid) = report.uuid {
        println!("[probe] 玩家 UUID: {uuid}");
    }
    if let Some(sid) = report.session_id {
        println!("[probe] sessionId: {sid}（v{}）", sid.version());
    }
    println!("[probe] login_finished 长度: {} 字节", report.login_finished_len);
    if let Some(id) = report.player_id {
        println!("[probe] entity id: {id}");
    }
    if let Some((x, y, z)) = report.position {
        println!("[probe] 出生位置: ({x:.2}, {y:.2}, {z:.2})");
    }
    println!("[probe] 收到区块: {} 个", report.chunks);
    if report.forgotten_chunks > 0 {
        println!("[probe] 丢弃区块: {} 个（移出视距）", report.forgotten_chunks);
    }
    println!("[probe] tab 列表: {:?}", report.tab);
    println!("[probe] 生成实体: {:?}", report.entities);
    if !report.removed_entities.is_empty() {
        println!("[probe] 移除实体: {:?}", report.removed_entities);
    }
    if !report.tab_removed.is_empty() {
        println!("[probe] tab 移除: {} 条", report.tab_removed.len());
    }
    if report.entity_moves > 0 {
        println!("[probe] 实体移动同步: {} 次", report.entity_moves);
    }
    if !report.chats.is_empty() {
        println!("[probe] 收到聊天 {} 条:", report.chats.len());
        for c in &report.chats {
            println!("          {c}");
        }
    }
    if !report.block_updates.is_empty() {
        println!("[probe] 方块更新 {} 条:", report.block_updates.len());
        for ((x, y, z), state) in &report.block_updates {
            println!("          ({x}, {y}, {z}) → 状态 {state}");
        }
    }
    if !report.hotbar.is_empty() {
        println!("[probe] 快捷栏 {} 格:", report.hotbar.len());
        for (slot, (item, count)) in &report.hotbar {
            let name = alloy_world::item(*item)
                .map(|i| i.name)
                .unwrap_or("<未知物品>");
            println!("          槽 {slot}: {name} ×{count}");
        }
    }
    if let Some(slot) = report.held_slot {
        println!("[probe] 选中槽位: {slot}");
    }
    println!("[probe] 收到帧: {} 个", client.log().len());
    println!("[probe] 结束原因: {}", report.stop_reason);

    // 按阶段统计
    for (label, stage) in [
        ("login", alloy_proto::Stage::Login),
        ("config", alloy_proto::Stage::Configuration),
        ("play", alloy_proto::Stage::Play),
    ] {
        let n = client.log().count_in_stage(stage);
        if n > 0 {
            println!("[probe]   {label}: {n} 帧");
        }
    }

    if let Some(dir) = out {
        if let Err(e) = dump(dir.as_str(), &client) {
            eprintln!("[probe] 导出抓包失败：{e}");
            std::process::exit(1);
        }
        println!("[probe] 抓包已写入 {dir}/frames.bin + index.tsv");
    }

    if !report.joined {
        std::process::exit(2);
    }
}

fn dump(dir: &str, client: &ProbeClient) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(format!("{dir}/frames.bin"), client.log().dump_frames())?;
    std::fs::write(format!("{dir}/index.tsv"), client.log().dump_index())?;
    Ok(())
}

/// `--face` 参数解析；认不出来的按 `up` 处理。
fn parse_face(s: &str) -> alloy_core::Direction {
    use alloy_core::Direction;
    match s {
        "down" => Direction::Down,
        "north" => Direction::North,
        "south" => Direction::South,
        "west" => Direction::West,
        "east" => Direction::East,
        _ => Direction::Up,
    }
}
