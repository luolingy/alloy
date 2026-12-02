//! Java ↔ Rust 的方块回流桥。
//!
//! 模组在 Java 侧注册方块时，id 必须由 Rust 侧分配 —— 否则两边对不上，
//! 区块一发过去就是一堆错方块（TASK.md §9 记过这个坑：Java 认为 bedrock=5、官方是 85）。
//!
//! 布局：官方 26.2 有 32366 个方块状态（`0..32365`），模组方块从 32366 起。
//! 这个下界直接取自 [`alloy_world::generated_blocks::STATE_COUNT`]，
//! 而那张表是从官方服务端 jar 导出的，所以「官方区间」永远不用手抄。
//!
//! 对应 Java 侧：`dev.alloy.compat.NativeBridge`。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use jni::objects::{JClass, JString};
use jni::sys::{jint, jstring};
use jni::JNIEnv;

/// 模组方块的起始 id（= 官方状态总数）。
pub fn mod_block_base() -> i32 {
    alloy_world::generated_blocks::STATE_COUNT as i32
}

/// 模组方块表：id → `namespace:path`。
struct ModBlocks {
    by_id: HashMap<i32, String>,
    next: i32,
}

fn table() -> &'static Mutex<ModBlocks> {
    static TABLE: OnceLock<Mutex<ModBlocks>> = OnceLock::new();
    TABLE.get_or_init(|| {
        Mutex::new(ModBlocks {
            by_id: HashMap::new(),
            next: mod_block_base(),
        })
    })
}

/// 注册一个模组方块，返回分配到的方块状态 id。
///
/// 同一个名字重复注册会拿到**同一个 id**（幂等），
/// 因为模组可能被重新初始化，重复分配会让 id 白白膨胀。
pub fn register_block(namespace: &str, path: &str) -> i32 {
    let name = format!("{namespace}:{path}");
    let mut t = table().lock().expect("模组方块表被毒化");
    if let Some((id, _)) = t.by_id.iter().find(|(_, v)| **v == name) {
        return *id;
    }
    let id = t.next;
    t.next += 1;
    t.by_id.insert(id, name);
    id
}

/// 已注册的模组方块数量。
pub fn mod_block_count() -> i32 {
    table().lock().expect("模组方块表被毒化").by_id.len() as i32
}

/// 按状态 id 反查方块名。
pub fn lookup_block(id: i32) -> Option<String> {
    table()
        .lock()
        .expect("模组方块表被毒化")
        .by_id
        .get(&id)
        .cloned()
}

/// 清空（测试用）。
pub fn reset() {
    let mut t = table().lock().expect("模组方块表被毒化");
    t.by_id.clear();
    t.next = mod_block_base();
}

// ---- JNI 导出 ----
//
// 函数名必须是 `Java_<包名下划线化>_<类名>_<方法名>`，
// 与 `dev.alloy.compat.NativeBridge` 的 native 声明一一对应。

fn read_string(env: &mut JNIEnv, s: &JString) -> String {
    match env.get_string(s) {
        Ok(v) => v.to_string_lossy().into_owned(),
        Err(_) => String::new(),
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_alloy_compat_NativeBridge_nativeRegisterBlock(
    mut env: JNIEnv,
    _class: JClass,
    namespace: JString,
    path: JString,
) -> jint {
    let ns = read_string(&mut env, &namespace);
    let p = read_string(&mut env, &path);
    register_block(&ns, &p)
}

#[no_mangle]
pub extern "system" fn Java_dev_alloy_compat_NativeBridge_nativeModBlockCount(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    mod_block_count()
}

#[no_mangle]
pub extern "system" fn Java_dev_alloy_compat_NativeBridge_nativeLookupBlock(
    mut env: JNIEnv,
    _class: JClass,
    state_id: jint,
) -> jstring {
    match lookup_block(state_id) {
        Some(name) => match env.new_string(name) {
            Ok(s) => s.into_raw(),
            Err(_) => std::ptr::null_mut(),
        },
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_alloy_compat_NativeBridge_nativeBackend(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    match env.new_string("rust") {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard, OnceLock};

    /// 这些测试共用一张全局模组方块表，而 `cargo test` 默认并行跑。
    /// 不串行化就会出现「A 刚 reset、B 就注册了两个」这类互相踩踏的假失败。
    fn lock() -> MutexGuard<'static, ()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn base_is_official_state_count() {
        assert_eq!(mod_block_base(), 32366, "官方 26.2 有 32366 个方块状态");
    }

    #[test]
    fn register_assigns_sequential_ids_from_base() {
        let _g = lock();
        reset();
        let a = register_block("demo", "ruby_block");
        let b = register_block("demo", "sapphire_block");
        assert_eq!(a, 32366);
        assert_eq!(b, 32367);
        assert_eq!(mod_block_count(), 2);
    }

    #[test]
    fn register_is_idempotent() {
        let _g = lock();
        reset();
        let a = register_block("demo", "ruby_block");
        let b = register_block("demo", "ruby_block");
        assert_eq!(a, b, "同名重复注册必须拿到同一个 id");
        assert_eq!(mod_block_count(), 1);
    }

    #[test]
    fn lookup_returns_full_name() {
        let _g = lock();
        reset();
        let id = register_block("forge_demo", "ruby_block");
        assert_eq!(lookup_block(id).as_deref(), Some("forge_demo:ruby_block"));
        assert_eq!(lookup_block(999_999), None);
    }

    #[test]
    fn reset_restores_base() {
        let _g = lock();
        reset();
        register_block("a", "b");
        reset();
        assert_eq!(mod_block_count(), 0);
        assert_eq!(register_block("a", "b"), 32366);
    }
}
