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
fn restore_then_save_round_trips_electron_dirs() {
    let store_dir = tempfile::tempdir().unwrap();
    let store = WarmStore::new(store_dir.path()).unwrap();
    let ud = tempfile::tempdir().unwrap();
    touch(&ud.path().join("GPUCache/a"));
    touch(&ud.path().join("Code Cache/b"));
    touch(&ud.path().join("Cache/c"));
    store.save_from(Engine::Electron, ud.path()).unwrap();
    let fresh = tempfile::tempdir().unwrap();
    store.restore_into(Engine::Electron, fresh.path()).unwrap();
    assert!(fresh.path().join("GPUCache/a").is_file());
    assert!(fresh.path().join("Code Cache/b").is_file());
    assert!(!fresh.path().join("Cache").exists());
}

#[test]
fn prune_keeps_only_gpu_and_code_caches() {
    let store_dir = tempfile::tempdir().unwrap();
    let store = WarmStore::new(store_dir.path()).unwrap();
    let cache = store.xdg_cache(Engine::Electron);
    for d in ["nvidia", "mesa_shader_cache", "radv_builtin_shaders64", "hml", "fontconfig"] {
        touch(&cache.join(d).join("f"));
    }
    let mut removed = store.prune(Engine::Electron).unwrap();
    removed.sort();
    assert_eq!(removed, ["fontconfig", "hml"]);
    for d in ["nvidia", "mesa_shader_cache", "radv_builtin_shaders64"] {
        assert!(cache.join(d).exists(), "{d}");
    }
    assert!(!cache.join("hml").exists() && !cache.join("fontconfig").exists());
}

#[test]
fn karui_restore_is_a_no_op() {
    let store_dir = tempfile::tempdir().unwrap();
    let store = WarmStore::new(store_dir.path()).unwrap();
    let ud = tempfile::tempdir().unwrap();
    store.restore_into(Engine::Karui, ud.path()).unwrap();
    assert_eq!(std::fs::read_dir(ud.path()).unwrap().count(), 0);
}
