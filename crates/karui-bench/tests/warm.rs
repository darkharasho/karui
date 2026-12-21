use karui_bench::warm::*;
use karui_bench::Engine;
use std::path::Path;

fn touch(p: &Path) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, "x").unwrap();
}

fn get<'a>(env: &'a [(&'static str, std::path::PathBuf)], key: &str) -> &'a Path {
    &env.iter().find(|(k, _)| *k == key).unwrap().1
}

#[test]
fn cold_env_never_points_at_warm_store() {
    let store_dir = tempfile::tempdir().unwrap();
    let run = tempfile::tempdir().unwrap();
    let store = WarmStore::new(store_dir.path()).unwrap();
    let env = run_env(run.path(), Condition::Cold, Some((&store, Engine::Karui)));
    assert!(!env.is_empty());
    for (k, p) in &env {
        assert!(p.starts_with(run.path()), "{k} = {}", p.display());
    }
}

#[test]
fn warm_env_uses_engine_store() {
    let store_dir = tempfile::tempdir().unwrap();
    let run = tempfile::tempdir().unwrap();
    let store = WarmStore::new(store_dir.path()).unwrap();
    let k = run_env(run.path(), Condition::Warm, Some((&store, Engine::Karui)));
    let e = run_env(run.path(), Condition::Warm, Some((&store, Engine::Electron)));
    assert_ne!(get(&k, "XDG_CACHE_HOME"), get(&e, "XDG_CACHE_HOME"));
    assert_eq!(get(&k, "XDG_CACHE_HOME"), store.xdg_cache(Engine::Karui));
    for env in [&k, &e] {
        assert_eq!(get(env, "LOCALAPPDATA"), get(env, "XDG_CACHE_HOME"));
        assert!(get(env, "XDG_CONFIG_HOME").starts_with(run.path()));
        assert!(get(env, "APPDATA").starts_with(run.path()));
    }
}

#[test]
fn restore_then_save_round_trips_the_whole_user_data() {
    let store_dir = tempfile::tempdir().unwrap();
    let store = WarmStore::new(store_dir.path()).unwrap();
    for engine in [Engine::Karui, Engine::Electron] {
        let ud = tempfile::tempdir().unwrap();
        for f in ["GPUCache/a", "Code Cache/b", "Cache/c", "GPUPersistentCache/d", "Local Storage/e", "settings.json", "cache/ecosystem.json", "SingletonLock", "RustronSingleton"] {
            touch(&ud.path().join(f));
        }
        std::fs::write(ud.path().join("settings.json"), "old").unwrap();
        store.save_from(engine, ud.path()).unwrap();
        // A fresh run: HML's data files are freshly seeded and must not be overwritten.
        let fresh = tempfile::tempdir().unwrap();
        std::fs::write(fresh.path().join("settings.json"), "seeded").unwrap();
        touch(&fresh.path().join("cache/ecosystem.json"));
        std::fs::write(fresh.path().join("cache/ecosystem.json"), "seeded").unwrap();
        store.restore_into(engine, fresh.path()).unwrap();
        for f in ["GPUCache/a", "Code Cache/b", "Cache/c", "GPUPersistentCache/d", "Local Storage/e"] {
            assert!(fresh.path().join(f).is_file(), "{engine:?} {f}");
        }
        assert_eq!(std::fs::read_to_string(fresh.path().join("settings.json")).unwrap(), "seeded");
        assert_eq!(std::fs::read_to_string(fresh.path().join("cache/ecosystem.json")).unwrap(), "seeded");
        assert!(!fresh.path().join("SingletonLock").exists());
        assert!(!fresh.path().join("RustronSingleton").exists());
    }
}

#[test]
fn engines_keep_separate_user_data() {
    let store_dir = tempfile::tempdir().unwrap();
    let store = WarmStore::new(store_dir.path()).unwrap();
    let ud = tempfile::tempdir().unwrap();
    touch(&ud.path().join("GPUCache/a"));
    store.save_from(Engine::Electron, ud.path()).unwrap();
    let fresh = tempfile::tempdir().unwrap();
    store.restore_into(Engine::Karui, fresh.path()).unwrap();
    assert_eq!(std::fs::read_dir(fresh.path()).unwrap().count(), 0);
}

#[test]
fn restore_without_a_saved_copy_is_a_no_op() {
    let store_dir = tempfile::tempdir().unwrap();
    let store = WarmStore::new(store_dir.path()).unwrap();
    let ud = tempfile::tempdir().unwrap();
    store.restore_into(Engine::Electron, ud.path()).unwrap();
    assert_eq!(std::fs::read_dir(ud.path()).unwrap().count(), 0);
}
