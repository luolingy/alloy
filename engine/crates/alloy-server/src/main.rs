//! Alloy 服务端主程序。
//!
//! 用法：
//! ```text
//! alloy-server [--addr 0.0.0.0:25565] [--seed 7] [--view-distance 4] [--motd "Alloy"]
//! ```

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use alloy_core::{BlockPos, ChunkPos, Direction, Uuid};
use alloy_net::{run_server, LogLevel, WorldProvider};
use alloy_proto::packets::play::{self as playpkt, GameEvent, ItemStack, SpawnInfo};
use alloy_proto::Writer;
use alloy_proto::nbt;
use alloy_world::{GeneratedChunk, WorldStore};

/// 进服时塞进快捷栏的方块（`minecraft:item` 注册名）。
///
/// 必须给物品：客户端手上没方块就不会发 `use_item_on`，服务端也就无从响应放置。
const STARTER_HOTBAR: [&str; 9] = [
    "minecraft:stone",
    "minecraft:dirt",
    "minecraft:grass_block",
    "minecraft:oak_planks",
    "minecraft:cobblestone",
    "minecraft:glass",
    "minecraft:sandstone",
    "minecraft:oak_log",
    "minecraft:bricks",
];

/// 命令行配置。
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub addr: String,
    pub seed: i64,
    pub view_distance: i32,
    pub motd: String,
    pub max_players: i32,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            addr: "0.0.0.0:25565".into(),
            seed: 0,
            view_distance: 4,
            motd: "Alloy · Rust 引擎".into(),
            max_players: 20,
        }
    }
}

/// 把 [`WorldStore`] 接到网络层上。
pub struct AlloyServer {
    pub config: ServerConfig,
    pub world: WorldStore,
    /// 已编码好的区块包缓存（`ChunkPos → 包体`）。
    ///
    /// 生成 + 编码一个区块约 1.5 ms，一个玩家进服要 25～81 个区块；
    /// 多玩家时每个人都要重算一遍完全没必要。缓存命中后只剩一次 `clone`（微秒级）。
    /// 上限 [CHUNK_CACHE_LIMIT] 个，超了就整体清空（超平坦世界重算很便宜，
    /// 用 LRU 的复杂度不值当）。
    chunks: Mutex<HashMap<ChunkPos, Arc<Vec<u8>>>>,
}

/// 区块缓存上限（视距 8 时一个玩家要 289 块，留足余量）。
const CHUNK_CACHE_LIMIT: usize = 4096;

impl WorldProvider for AlloyServer {
    fn motd(&self) -> String {
        self.config.motd.clone()
    }

    fn max_players(&self) -> i32 {
        self.config.max_players
    }

    fn view_distance(&self) -> i32 {
        self.config.view_distance
    }

    fn spawn_info(&self) -> SpawnInfo {
        SpawnInfo {
            dimension_type: 0, // minecraft:dimension_type 注册表里 overworld = 0（抓包实测）
            dimension: "minecraft:overworld".into(),
            seed: self.world.seed(),
            game_type: 1, // 创造模式，方便查看世界
            previous_game_type: -1,
            is_debug: false,
            is_flat: true,
            has_last_death_location: false,
            portal_cooldown: 0,
            // 超平坦世界的「海平面」跟着地表走：官方默认超平坦把层铺在 y=-64..-61，
            // 这里写 63 会让客户端雾效/天空色按海平面 63 算，和实际地形对不上。
            sea_level: self.world.surface_y(),
        }
    }

    fn spawn_position(&self) -> (f64, f64, f64) {
        self.world.spawn_position()
    }

    fn config_packets(&self) -> Vec<Vec<u8>> {
        alloy_world::config_packets()
    }

    fn play_intro(&self, player_id: i32, _name: &str, _uuid: Uuid) -> Vec<Vec<u8>> {        let mut out = Vec::new();
        let (sx, sy, sz) = self.world.spawn_position();
        let center = ChunkPos::new((sx as i32) >> 4, (sz as i32) >> 4);
        let radius = self.config.view_distance;

        // 1) login
        let mut w = Writer::new();
        playpkt::write_login(
            &mut w,
            player_id,
            false,
            &["minecraft:overworld"],
            self.config.max_players,
            radius,
            radius,
            false,
            true,
            false,
            &self.spawn_info(),
            false, // online_mode
            false, // enforces_secure_chat
        );
        out.push(w.into_vec());

        // 2) 区块缓存中心与半径
        let mut w = Writer::new();
        playpkt::write_set_chunk_cache_center(&mut w, center.x, center.z);
        out.push(w.into_vec());

        let mut w = Writer::new();
        playpkt::write_set_chunk_cache_radius(&mut w, radius);
        out.push(w.into_vec());

        // 3) 出生点 / 能力 / 游戏模式 / 时间
        let mut w = Writer::new();
        playpkt::write_set_default_spawn_position(
            &mut w,
            "minecraft:overworld",
            BlockPos::new(0, self.world.surface_y() + 1, 0),
            0.0,
            0.0,
        );
        out.push(w.into_vec());

        let mut w = Writer::new();
        playpkt::write_player_abilities(&mut w, true, false, true, true, 0.05, 0.1);
        out.push(w.into_vec());

        let mut w = Writer::new();
        playpkt::write_game_event(&mut w, GameEvent::ChangeGameMode, 1.0);
        out.push(w.into_vec());

        let mut w = Writer::new();
        playpkt::write_set_time(&mut w, 6000);
        out.push(w.into_vec());

        // 4) 区块（由近到远，按原版的三段式批次下发）
        //
        // 原版 `PlayerChunkSender.sendNextChunks`：chunk_batch_start → N 个 chunk
        // → chunk_batch_finished(N)。客户端靠 finished 里的数量回算每 tick 想要多少块，
        // 少了这两个包它会一直以为区块没下发完。
        let chunks = self.chunks_around(center, radius);
        let mut w = Writer::new();
        playpkt::write_chunk_batch_start(&mut w);
        out.push(w.into_vec());

        for packet in &chunks {
            out.push(packet.clone());
        }

        let mut w = Writer::new();
        playpkt::write_chunk_batch_finished(&mut w, chunks.len() as i32);
        out.push(w.into_vec());

        // 5) 绝对传送
        let mut w = Writer::new();
        playpkt::write_player_position(&mut w, 1, (sx, sy, sz), (0.0, 0.0, 0.0), 0.0, 0.0, 0);
        out.push(w.into_vec());

        // 5.5) 「地形发完了」—— 不发给这个包，客户端会一直停在「加载地形」界面。
        //
        // 客户端 `LevelLoadTracker` 是个三段状态机：
        //   WaitingForServer --(收到 LEVEL_CHUNKS_LOAD_START)--> WaitingForPlayerChunk
        //   --(玩家所在区块渲染完)--> ClientLevelReady --(延迟 500ms)--> 关界面
        // 原版在 `ServerPlayer` 发完首批区块后补这一发；我们之前漏了，
        // 于是状态机永远停在第一段。事件 id = 13，参数是 0.0。
        let mut w = Writer::new();
        playpkt::write_game_event(&mut w, GameEvent::WaitForLevelChunks, 0.0);
        out.push(w.into_vec());

        // 6) 欢迎语
        let mut w = Writer::new();
        playpkt::write_system_chat(
            &mut w,
            &nbt::text_component("欢迎来到 Alloy（Rust 引擎 · MC 26.2）", Some("aqua")),
            false,
        );
        out.push(w.into_vec());

        out
    }

    fn chunk_packet(&self, pos: ChunkPos) -> Option<Vec<u8>> {
        Some(self.cached_chunk(pos))
    }

    fn break_block(&self, pos: BlockPos) -> Option<Vec<u8>> {
        if !self.world.break_block(pos) {
            return None; // 本来就是空气，或者坐标越界
        }
        // ★ 改动过的区块必须让缓存失效，否则玩家重进还会看到旧地形
        self.invalidate_around(pos);

        let mut w = Writer::new();
        playpkt::write_block_update(&mut w, pos, 0); // 0 = 空气
        Some(w.into_vec())
    }

    /// 改方块之后补发光照。
    ///
    /// 光只算受影响的那几个区块（贴边时 2 个、角上 4 个），
    /// 不重新编码方块段 —— 方块客户端已经有了，缺的只是光。
    fn light_updates(&self, pos: BlockPos) -> Vec<Vec<u8>> {
        alloy_world::chunks_affected_by(pos)
            .into_iter()
            .map(|chunk| {
                let mut w = Writer::new();
                let light = alloy_world::sky_light_data(&self.world.sky_light(chunk));
                playpkt::write_light_update(&mut w, chunk, &light);
                w.into_vec()
            })
            .collect()
    }

    fn hotbar(&self) -> Vec<ItemStack> {
        STARTER_HOTBAR
            .iter()
            .filter_map(|name| alloy_world::find_item(name).map(|id| ItemStack::new(id as i32, 64)))
            .collect()
    }

    fn use_item_on(&self, pos: BlockPos, face: Direction, held: ItemStack) -> Option<Vec<u8>> {
        // 手上不是方块物品就什么都不放（剑、苹果等）
        let state = alloy_world::places_block(held.item)?;
        // 原版语义：新方块放在「被点击方块的被点击面外侧」
        let target = pos.relative(face);
        if !self.world.place_block(target, state) {
            return None; // 那里已经有方块了，或者超出世界高度
        }
        self.invalidate_around(target);

        let mut w = Writer::new();
        playpkt::write_block_update(&mut w, target, state);
        Some(w.into_vec())
    }

    fn on_player_join(&self, name: &str, _uuid: Uuid) -> Vec<Vec<u8>> {        let mut w = Writer::new();
        playpkt::write_system_chat(
            &mut w,
            &nbt::text_component(&format!("{name} 加入了游戏"), Some("yellow")),
            false,
        );
        vec![w.into_vec()]
    }
}

impl AlloyServer {
    pub fn new(config: ServerConfig) -> Self {
        let world = WorldStore::new(config.seed);
        AlloyServer {
            config,
            world,
            chunks: Mutex::new(HashMap::new()),
        }
    }

    /// 取一个区块的包体，命中缓存就直接克隆。
    fn cached_chunk(&self, pos: ChunkPos) -> Vec<u8> {
        if let Some(hit) = self.chunks.lock().unwrap().get(&pos) {
            return hit.as_ref().clone();
        }
        let packet = Arc::new(chunk_packet(&self.world.generate_chunk(pos)));
        let mut cache = self.chunks.lock().unwrap();
        if cache.len() >= CHUNK_CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(pos, Arc::clone(&packet));
        packet.as_ref().clone()
    }

    /// 缓存里的区块数（测试用）。
    pub fn cached_chunk_count(&self) -> usize {
        self.chunks.lock().unwrap().len()
    }

    /// 丢掉一个方块改动波及的**所有**区块缓存。
    ///
    /// 不只是它自己那块：光照外扩一格，贴边（甚至角上）的改动会让邻居的
    /// 光也变，邻居的缓存包同样是旧的。名单由
    /// [`alloy_world::chunks_affected_by`] 给，和标脏用的是同一份逻辑。
    fn invalidate_around(&self, pos: BlockPos) {
        let mut cache = self.chunks.lock().unwrap();
        for chunk in alloy_world::chunks_affected_by(pos) {
            cache.remove(&chunk);
        }
    }

    /// 中心区块周围 (2r+1)² 个区块，按距中心由近到远排序。
    fn chunks_around(&self, center: ChunkPos, radius: i32) -> Vec<Vec<u8>> {
        let mut positions = Vec::new();
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                positions.push(ChunkPos::new(center.x + dx, center.z + dz));
            }
        }
        positions.sort_by_key(|p| p.distance(center));
        positions.iter().map(|p| self.cached_chunk(*p)).collect()
    }
}

/// 把一个区块编码成 `level_chunk_with_light` 包。
pub fn chunk_packet(chunk: &GeneratedChunk) -> Vec<u8> {
    let mut w = Writer::with_capacity(4096);
    playpkt::write_level_chunk_with_light(
        &mut w,
        chunk.pos,
        &chunk.heightmaps_bytes(),
        &chunk.sections_bytes(),
        &chunk.light_data(),
    );
    w.into_vec()
}

fn main() {
    let mut config = ServerConfig::default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let key = args[i].as_str();
        let value = args.get(i + 1).cloned();
        match (key, value) {
            ("--addr", Some(v)) => {
                config.addr = v;
                i += 2;
            }
            ("--seed", Some(v)) => {
                config.seed = v.parse().unwrap_or(0);
                i += 2;
            }
            ("--view-distance", Some(v)) => {
                config.view_distance = v.parse().unwrap_or(4);
                i += 2;
            }
            ("--motd", Some(v)) => {
                config.motd = v;
                i += 2;
            }
            ("--help" | "-h", _) => {
                println!("用法: alloy-server [--addr HOST:PORT] [--seed N] [--view-distance N] [--motd TEXT]");
                return;
            }
            _ => i += 1,
        }
    }

    println!(
        "[alloy] 启动：seed={} 视距={} motd={}",
        config.seed, config.view_distance, config.motd
    );
    let addr = config.addr.clone();
    let server = Arc::new(AlloyServer::new(config));
    if let Err(e) = run_server(&addr, server, LogLevel::ON) {
        eprintln!("[alloy] 服务端退出：{e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloy_proto::Reader;

    fn server() -> AlloyServer {
        AlloyServer::new(ServerConfig::default())
    }

    #[test]
    fn chunks_are_wrapped_in_a_batch() {
        let mut config = ServerConfig::default();
        config.view_distance = 2;
        let s = AlloyServer::new(config);
        let packets = s.play_intro(1, "tester", Uuid::offline_player("tester"));

        let start = packets
            .iter()
            .position(|p| p[0] as i32 == alloy_proto::ids::ID_PLAY_CHUNK_BATCH_START)
            .expect("必须有 chunk_batch_start");
        let finished = packets
            .iter()
            .position(|p| p[0] as i32 == alloy_proto::ids::ID_PLAY_CHUNK_BATCH_FINISHED)
            .expect("必须有 chunk_batch_finished");

        assert!(start < finished, "批次开始必须在结束之前");
        let chunks = packets[start..finished]
            .iter()
            .filter(|p| p[0] as i32 == alloy_proto::ids::ID_PLAY_LEVEL_CHUNK_WITH_LIGHT)
            .count();
        assert_eq!(chunks, 25, "25 个区块都在批次里");

        // finished 里带的数量必须和实际发出去的一致
        let mut r = Reader::new(&packets[finished][1..]);
        assert_eq!(r.varint().unwrap(), 25);
    }

    #[test]
    fn break_block_emits_update_and_drops_cache() {
        let s = server();
        let surface = s.world.surface_y();
        let pos = BlockPos::new(1, surface, 1);

        // 先让这个区块进缓存
        let before = s.cached_chunk(pos.chunk());
        assert_eq!(s.cached_chunk_count(), 1);

        let packet = s.break_block(pos).expect("地表方块应该能挖掉");
        assert_eq!(packet[0] as i32, alloy_proto::ids::ID_PLAY_BLOCK_UPDATE);
        let mut r = Reader::new(&packet[1..]);
        assert_eq!(r.block_pos().unwrap(), pos);
        assert_eq!(r.varint().unwrap(), 0, "挖掉之后是空气");

        assert_eq!(s.cached_chunk_count(), 0, "改动必须让区块缓存失效");
        let after = s.cached_chunk(pos.chunk());
        assert_ne!(before, after, "重新生成的区块应该不一样了");

        // 挖空气不再产生包
        assert!(s.break_block(pos).is_none());
        // 越界坐标也不产生包
        assert!(s.break_block(BlockPos::new(0, 10_000, 0)).is_none());
    }

    #[test]
    fn break_block_rejects_out_of_world_y() {
        let s = server();
        assert!(s.break_block(BlockPos::new(0, alloy_core::MAX_Y + 5, 0)).is_none());
        assert_eq!(s.world.edit_count(), 0);
    }

    #[test]
    fn hotbar_is_nine_placeable_blocks() {
        let s = server();
        let bar = s.hotbar();
        assert_eq!(bar.len(), 9, "快捷栏正好 9 格");
        for (i, it) in bar.iter().enumerate() {
            assert!(!it.is_empty(), "第 {i} 格不该是空的");
            assert_eq!(it.count, 64);
            assert!(
                alloy_world::places_block(it.item).is_some(),
                "第 {i} 格（物品 {}）必须能放置",
                it.item
            );
        }
    }

    #[test]
    fn use_item_on_places_against_the_clicked_face() {
        let s = server();
        let surface = s.world.surface_y();
        let clicked = BlockPos::new(2, surface, 2);
        let stone_item = alloy_world::find_item("minecraft:stone").unwrap() as i32;
        let stone_state = alloy_world::first_state("minecraft:stone").unwrap();

        // 点地表方块的上面 → 新方块落在它上方
        let packet = s
            .use_item_on(clicked, Direction::Up, ItemStack::new(stone_item, 64))
            .expect("应该能放上去");
        assert_eq!(packet[0] as i32, alloy_proto::ids::ID_PLAY_BLOCK_UPDATE);

        let mut r = Reader::new(&packet[1..]);
        assert_eq!(r.block_pos().unwrap(), BlockPos::new(2, surface + 1, 2));
        assert_eq!(r.varint().unwrap(), stone_state as i32);
        assert_eq!(s.world.block_at(BlockPos::new(2, surface + 1, 2)), stone_state);
    }

    #[test]
    fn use_item_on_refuses_non_block_items_and_occupied_cells() {
        let s = server();
        let surface = s.world.surface_y();
        let clicked = BlockPos::new(3, surface, 3);
        let stone_item = alloy_world::find_item("minecraft:stone").unwrap() as i32;

        // 手里拿剑：什么都不放
        let sword = alloy_world::find_item("minecraft:diamond_sword").unwrap() as i32;
        assert!(s.use_item_on(clicked, Direction::Up, ItemStack::new(sword, 1)).is_none());

        // 目标格已经有方块（点地表方块的下方 = 泥土）：不能覆盖
        assert!(s.use_item_on(clicked, Direction::Down, ItemStack::new(stone_item, 64)).is_none());
        assert_eq!(s.world.edit_count(), 0);
    }

    #[test]
    fn placing_drops_the_chunk_cache() {
        let s = server();
        let surface = s.world.surface_y();
        let _ = s.cached_chunk(ChunkPos::new(0, 0));
        assert_eq!(s.cached_chunk_count(), 1);

        let stone_item = alloy_world::find_item("minecraft:stone").unwrap() as i32;
        s.use_item_on(
            BlockPos::new(1, surface, 1),
            Direction::Up,
            ItemStack::new(stone_item, 64),
        )
        .expect("应该能放");

        assert_eq!(s.cached_chunk_count(), 0, "放置也要让区块缓存失效");
    }

    #[test]
    fn border_edit_drops_the_neighbour_cache_too() {
        let s = server();
        let surface = s.world.surface_y();
        let _ = s.cached_chunk(ChunkPos::new(0, 0));
        let _ = s.cached_chunk(ChunkPos::new(1, 0));
        assert_eq!(s.cached_chunk_count(), 2);

        // 区块 0 的最右一列：邻居区块 1 靠边那一列的光会跟着变
        s.break_block(BlockPos::new(15, surface, 8)).expect("应该能挖");

        assert_eq!(s.cached_chunk_count(), 0, "邻居的缓存包也是旧的，必须一起丢");
    }

    #[test]
    fn light_updates_follow_the_block_position() {
        let s = server();
        let surface = s.world.surface_y();

        // 区块中间：只补自己那一块
        let center = s.light_updates(BlockPos::new(8, surface, 8));
        assert_eq!(center.len(), 1);
        assert_eq!(center[0][0] as i32, alloy_proto::ids::ID_PLAY_LIGHT_UPDATE);

        // 区块角上：自己 + 两个正交邻居 + 斜邻居
        let corner = s.light_updates(BlockPos::new(0, surface, 0));
        assert_eq!(corner.len(), 4, "角上的改动波及四个区块");

        // 每个包都必须是「VarInt x | VarInt z | 光照体」，且坐标能解出来
        let mut coords: Vec<(i32, i32)> = corner
            .iter()
            .map(|p| {
                let mut r = Reader::new(&p[1..]);
                (r.varint().unwrap(), r.varint().unwrap())
            })
            .collect();
        coords.sort();
        assert_eq!(coords, vec![(-1, -1), (-1, 0), (0, -1), (0, 0)]);
    }

    #[test]
    fn light_update_matches_the_chunk_packet_light() {
        // 补发的光必须和整块下发时的光逐字节一致，否则玩家会看到「挖完变亮、
        // 走开再回来又变回去」的抖动。
        let s = server();
        let surface = s.world.surface_y();
        s.break_block(BlockPos::new(15, surface, 8)).expect("应该能挖");

        let updates = s.light_updates(BlockPos::new(15, surface, 8));
        let update = updates
            .iter()
            .find(|p| {
                let mut r = Reader::new(&p[1..]);
                (r.varint().unwrap(), r.varint().unwrap()) == (1, 0)
            })
            .expect("必须有区块 (1,0) 的补发");

        let chunk_packet = s.cached_chunk(ChunkPos::new(1, 0));
        // 整块包以光照体结尾，长度可以直接从补发包推出来（去掉 id + 两个 VarInt 坐标）
        let light_len = update.len() - 3;
        assert_eq!(
            &chunk_packet[chunk_packet.len() - light_len..],
            &update[3..],
            "两条路径的光照体必须逐字节相同"
        );
    }

    #[test]
    fn play_intro_starts_with_login() {
        let s = server();
        let packets = s.play_intro(1, "tester", Uuid::offline_player("tester"));
        assert_eq!(packets[0][0] as i32, alloy_proto::ids::ID_PLAY_LOGIN);
    }

    /// 少了这个包，客户端会永远停在「加载地形」。
    ///
    /// `LevelLoadTracker` 是 WaitingForServer → WaitingForPlayerChunk →
    /// ClientLevelReady 的三段状态机，只有 `LEVEL_CHUNKS_LOAD_START`（事件 13）
    /// 能把第一段推到第二段。
    #[test]
    fn play_intro_tells_the_client_chunks_are_loaded() {
        let s = server();
        let packets = s.play_intro(1, "tester", Uuid::offline_player("tester"));

        let ev = packets
            .iter()
            .find(|p| p[0] as i32 == alloy_proto::ids::ID_PLAY_GAME_EVENT && p[1] == 13)
            .expect("必须发 game_event(LEVEL_CHUNKS_LOAD_START=13)");
        assert_eq!(ev.len(), 6, "u8 事件 + f32 参数");
        assert_eq!(&ev[2..6], &[0, 0, 0, 0], "参数是 0.0");

        // 必须在区块之后 —— 客户端那时才认为地形到齐了
        let last_chunk = packets
            .iter()
            .rposition(|p| p[0] as i32 == alloy_proto::ids::ID_PLAY_LEVEL_CHUNK_WITH_LIGHT)
            .unwrap();
        let ev_at = packets
            .iter()
            .rposition(|p| p[0] as i32 == alloy_proto::ids::ID_PLAY_GAME_EVENT && p[1] == 13)
            .unwrap();
        assert!(ev_at > last_chunk, "13 号事件要在区块之后");
    }

    #[test]
    fn play_intro_contains_expected_chunk_count() {
        let mut config = ServerConfig::default();
        config.view_distance = 2;
        let s = AlloyServer::new(config);
        let packets = s.play_intro(1, "tester", Uuid::offline_player("tester"));
        let chunks = packets
            .iter()
            .filter(|p| p[0] as i32 == alloy_proto::ids::ID_PLAY_LEVEL_CHUNK_WITH_LIGHT)
            .count();
        assert_eq!(chunks, 25, "视距 2 → 5×5=25 个区块");
    }

    #[test]
    fn play_intro_ends_with_position_and_chat() {
        let s = server();
        let packets = s.play_intro(1, "tester", Uuid::offline_player("tester"));
        let n = packets.len();
        // 顺序：… → player_position → game_event(13) → system_chat
        assert_eq!(packets[n - 3][0] as i32, alloy_proto::ids::ID_PLAY_PLAYER_POSITION);
        assert_eq!(packets[n - 2][0] as i32, alloy_proto::ids::ID_PLAY_GAME_EVENT);
        assert_eq!(packets[n - 1][0] as i32, alloy_proto::ids::ID_PLAY_SYSTEM_CHAT);
    }

    #[test]
    fn chunks_are_sorted_nearest_first() {
        let s = server();
        let chunks = s.chunks_around(ChunkPos::new(0, 0), 2);
        assert_eq!(chunks.len(), 25);
        // 包体里紧跟 packet id 的就是 chunkX / chunkZ（两个 i32）
        let mut r = Reader::new(&chunks[0][1..]);
        assert_eq!(r.i32().unwrap(), 0);
        assert_eq!(r.i32().unwrap(), 0);

        let mut last = 0;
        for c in &chunks {
            let mut r = Reader::new(&c[1..]);
            let pos = ChunkPos::new(r.i32().unwrap(), r.i32().unwrap());
            let d = pos.distance(ChunkPos::new(0, 0));
            assert!(d >= last, "区块没有按距离排序");
            last = d;
        }
    }

    #[test]
    fn chunk_cache_reuses_encoded_packets() {
        let s = server();
        assert_eq!(s.cached_chunk_count(), 0);

        let first = s.cached_chunk(ChunkPos::new(3, 4));
        assert_eq!(s.cached_chunk_count(), 1);

        let second = s.cached_chunk(ChunkPos::new(3, 4));
        assert_eq!(s.cached_chunk_count(), 1, "同一个区块不该重复缓存");
        assert_eq!(first, second, "缓存命中和首次生成必须逐字节相同");

        // 换一个区块才增长
        let _ = s.cached_chunk(ChunkPos::new(3, 5));
        assert_eq!(s.cached_chunk_count(), 2);
    }

    #[test]
    fn spawn_info_dimension_is_overworld_zero() {
        let s = server();
        let info = s.spawn_info();
        assert_eq!(info.dimension_type, 0);
        assert_eq!(info.dimension, "minecraft:overworld");
    }

    #[test]
    fn chunk_packet_decodes() {
        let s = server();
        let chunk = s.world.generate_chunk(ChunkPos::new(1, 1));
        let packet = chunk_packet(&chunk);
        assert_eq!(packet[0] as i32, alloy_proto::ids::ID_PLAY_LEVEL_CHUNK_WITH_LIGHT);
        let mut r = Reader::new(&packet[1..]);
        assert_eq!(r.i32().unwrap(), 1);
        assert_eq!(r.i32().unwrap(), 1);
    }

    #[test]
    fn bench_play_intro() {
        let s = AlloyServer::new(ServerConfig { view_distance: 2, ..Default::default() });
        let t = std::time::Instant::now();
        let packets = s.play_intro(1, "x", Uuid::offline_player("x"));
        eprintln!("play_intro 首次: {} 包, {} ms", packets.len(), t.elapsed().as_millis());
        let total: usize = packets.iter().map(|p| p.len()).sum();
        eprintln!("总字节 {}", total);

        // 第二个玩家进来时区块全在缓存里
        let t = std::time::Instant::now();
        let packets2 = s.play_intro(2, "y", Uuid::offline_player("y"));
        eprintln!("play_intro 缓存命中: {} 包, {} ms", packets2.len(), t.elapsed().as_millis());

        // 只有 login 包里的 playerId 不同，区块包必须逐字节一致
        let chunks = |v: &Vec<Vec<u8>>| -> Vec<Vec<u8>> {
            v.iter()
                .filter(|p| p[0] as i32 == alloy_proto::ids::ID_PLAY_LEVEL_CHUNK_WITH_LIGHT)
                .cloned()
                .collect()
        };
        assert_eq!(chunks(&packets), chunks(&packets2), "缓存命中不该改变区块内容");
    }

    #[test]
    fn config_packets_are_non_empty() {
        let s = server();
        let packets = s.config_packets();
        assert!(packets.len() >= 30);
    }
}
