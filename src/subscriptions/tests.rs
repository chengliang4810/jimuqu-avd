use super::*;
use sites::{Catalog, CatalogLink};
use std::{future::ready, path::Path};

fn app(path: &Path) -> Result<App> {
    let db = open_database(path)?;
    Ok(App {
        auth: auth::Access::new(Uuid::new_v4().to_string(), &db)?,
        db,
        c: Config::default(),
        net: network::offline()?,
        preview: None,
        scan: false,
        scanning: false,
        logs: vec![],
        running: Default::default(),
    })
}

fn fixture(page: u32, codes: &[u32], has_next: bool) -> Catalog {
    Catalog {
        page,
        has_next,
        status: "HTTP/2 200".into(),
        links: codes
            .iter()
            .map(|n| CatalogLink {
                site: "GetAV",
                url: format!("https://getav.co/zh/videos/test-{n:02}"),
                title: format!("测试 {n}"),
            })
            .collect(),
    }
}

fn count(db: &Connection) -> usize {
    db.query_row("select count(*) from jobs", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn filters_build_only_selected_parameters() -> Result<()> {
    let mut f = Filters::default();
    assert_eq!(f.url(1), sites::GETAV);
    assert_eq!(Feed::GetAv(&f).hint(), "getav");
    assert_eq!(Feed::Jable.url(1), sites::JABLE);
    assert_eq!(
        Feed::Jable.url(3),
        "https://jable.tv/categories/chinese-subtitle/3/"
    );
    f.ai = false;
    assert_eq!(f.url(2), "https://getav.co/zh/hot?page=2&sort=daily");
    assert_eq!(Feed::GetAv(&f).hint(), "raw");
    f = Filters {
        censorship: "uncensored".into(),
        solo: true,
        uhd: true,
        ai: false,
        subtitles: "all".into(),
        year: Some(2026),
        sort: "weekly".into(),
        duration: "veryLong".into(),
    };
    f.validate()?;
    assert_eq!(
        f.url(17),
        "https://getav.co/zh/hot?page=17&sort=weekly&censorship=uncensored&solo=1&sub=1&subMode=all&4k=1&year=2026&duration=veryLong"
    );
    assert_eq!(Feed::GetAv(&f).hint(), "uncensored");
    f.censorship = "censored".into();
    f.subtitles = "exact".into();
    f.year = None;
    assert_eq!(Feed::GetAv(&f).hint(), "censored");
    f.ai = true;
    assert_eq!(Feed::GetAv(&f).hint(), "getav");
    assert_eq!(
        f.url(2),
        "https://getav.co/zh/hot?uc=1&page=2&sort=weekly&censorship=censored&solo=1&sub=1&4k=1&duration=veryLong"
    );
    for duration in ["short", "medium", "long", "veryLong"] {
        f.duration = duration.into();
        f.validate()?;
        assert!(f.url(3).ends_with(&format!("&duration={duration}")));
    }
    f.year = Some(2018);
    assert!(f.validate().is_err());
    f.year = None;
    f.sort = "daily&page=33".into();
    assert!(f.validate().is_err());
    for per_scan in [0, 21] {
        assert!(Paging { per_scan, limit: 0 }.validate().is_err());
    }
    Ok(())
}

#[tokio::test]
async fn resume_after_restart_skip_duplicates_and_recover_failed_page() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let db = temp.path().join("avd.db");
    let state = Arc::new(Mutex::new(app(&db)?));
    let filters = Filters {
        year: Some(2026),
        ..Default::default()
    };
    let feed = Feed::GetAv(&filters);
    let mut requested = vec![];
    scan_feed(&state, feed, Paging::default(), |url| {
        requested.push(url);
        let n = requested.len() as u32;
        ready(Ok(fixture(n, &[n, n + 1], true)))
    })
    .await;
    assert_eq!(requested, [filters.url(1), filters.url(2)]);
    assert_eq!(count(&state.lock().await.db), 3);
    drop(state);
    let state = Arc::new(Mutex::new(app(&db)?));
    assert_eq!(cursor(&state.lock().await.db, "GetAV")?, 3);
    requested.clear();
    scan_feed(&state, feed, Paging::default(), |url| {
        requested.push(url);
        ready(if requested.len() == 1 {
            Ok(fixture(1, &[1, 2], true))
        } else {
            Err(anyhow::anyhow!("网络断开"))
        })
    })
    .await;
    assert_eq!(requested, [filters.url(1), filters.url(3)]);
    assert_eq!(cursor(&state.lock().await.db, "GetAV")?, 3);
    requested.clear();
    scan_feed(
        &state,
        feed,
        Paging {
            per_scan: 5,
            limit: 4,
        },
        |url| {
            requested.push(url);
            // 第三页均已在数据库里，但仍须扫描下一页。
            ready(Ok(match requested.len() {
                1 => fixture(1, &[1, 2], true),
                2 => fixture(3, &[3], true),
                3 => fixture(4, &[4], true),
                _ => panic!("超过截止页"),
            }))
        },
    )
    .await;
    assert_eq!(requested, [filters.url(1), filters.url(3), filters.url(4)]);
    let app = state.lock().await;
    assert_eq!(cursor(&app.db, "GetAV")?, 2);
    assert_eq!(count(&app.db), 4);
    Ok(())
}

#[tokio::test]
async fn jable_challenge_keeps_its_cursor_without_stalling_getav() -> Result<()> {
    let state = Arc::new(Mutex::new(app(Path::new(":memory:"))?));
    state
        .lock()
        .await
        .db
        .execute_batch("insert into scan_progress values ('Jable',7),('GetAV',4)")?;

    // NAS 上的验证页不应被当作空目录，或重置其他站点的进度。
    let service = Router::new().route(
        "/",
        get(|| async { (StatusCode::FORBIDDEN, [("cf-mitigated", "challenge")], "") }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    let server = tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
    let net = network::open(&Config::default(), None).await?;
    scan_feed(&state, Feed::Jable, Paging::default(), |_| {
        sites::scan(&net.client, &url)
    })
    .await;
    server.abort();
    {
        let app = state.lock().await;
        assert_eq!(app.logs.len(), 1);
        assert!(app.logs[0].message.contains("403 · Cloudflare"));
        assert_eq!(count(&app.db), 0);
    }

    let filters = Filters::default();
    scan_feed(&state, Feed::GetAv(&filters), Paging::default(), |url| {
        let page = if url == filters.url(1) { 1 } else { 4 };
        assert_eq!(url, filters.url(page));
        ready(Ok(fixture(page, &[page], true)))
    })
    .await;
    let app = state.lock().await;
    assert_eq!(next_pages(&app.db), json!({"jable":7,"getav":5}));
    assert_eq!(count(&app.db), 2);
    Ok(())
}

#[test]
fn filter_reset_and_edition_identity_are_independent() -> Result<()> {
    let mut app = app(Path::new(":memory:"))?;
    let original = Config::default();
    let mut c = original.clone();
    c.getav_filters.ai = false;
    c.getav_filters.censorship = "uncensored".into();
    app.db
        .execute_batch("insert into scan_progress values('GetAV',5), ('Jable',7);")?;
    save(&app.db, &original, &c)?;
    assert_eq!(next_pages(&app.db), json!({"getav":2,"jable":7}));
    let feed = Feed::GetAv(&c.getav_filters);
    let mut seen = HashSet::new();
    assert_eq!(
        commit_page(&mut app, feed, 1, 0, &mut seen, fixture(1, &[1], true))?,
        Some(2)
    );
    let kind: String =
        app.db
            .query_row("select json_extract(meta,'$.kind') from jobs", [], |r| {
                r.get(0)
            })?;
    assert_eq!(kind, "U");
    let url = "https://getav.co/zh/videos/test-01?uc=0";
    assert_eq!(app.add(url, "", "")?, 0);
    assert_eq!(app.add(url, "raw", "")?, 0);
    assert_eq!(
        app.add("https://getav.co/zh/videos/test-01", "getav", "")?,
        1
    );
    assert_eq!(count(&app.db), 2);
    assert_eq!(
        commit_page(&mut app, feed, 2, 0, &mut seen, fixture(2, &[1], true))?,
        None
    );
    let mut bad = fixture(2, &[2, 3], true);
    bad.links[1].url = "invalid".into();
    assert!(commit_page(&mut app, feed, 2, 0, &mut seen, bad).is_err());
    assert_eq!(count(&app.db), 2);
    assert_eq!(cursor(&app.db, "GetAV")?, 2);
    assert_eq!(
        commit_page(&mut app, feed, 2, 0, &mut seen, fixture(2, &[2], false))?,
        None
    );
    assert_eq!(count(&app.db), 3);
    assert_eq!(
        commit_page(&mut app, feed, 1, 0, &mut seen, fixture(1, &[], false))?,
        None
    );
    assert!(app.logs[0].message.contains("没有符合条件"));
    Ok(())
}

#[tokio::test]
async fn settings_change_discards_in_flight_catalog() -> Result<()> {
    let state = Arc::new(Mutex::new(app(Path::new(":memory:"))?));
    let f = Filters::default();
    scan_feed(&state, Feed::GetAv(&f), Paging::default(), |_| async {
        state.lock().await.scan = true;
        Ok(fixture(1, &[1], true))
    })
    .await;
    assert_eq!(count(&state.lock().await.db), 0);
    Ok(())
}

#[tokio::test]
async fn confirmed_cleanup_and_actor_exclusion() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("state.db");
    let mut a = app(&path)?;
    let code = format!("QA-{}", Uuid::new_v4());
    let dir = tmp.path().join(&code);
    fs::create_dir_all(dir.join("actors"))?;
    for file in [
        format!("{code}.mp4"),
        format!("{code}.nfo"),
        "actors/0.jpg".into(),
        "note.txt".into(),
    ] {
        fs::write(dir.join(file), b"test")?;
    }
    let key = format!("{code}-M-C");
    let cache = Path::new(storage::TEMP).join(format!("{key}.parts/1234567890abcdef"));
    fs::create_dir_all(&cache)?;
    fs::write(cache.join("0.ts"), b"test")?;
    let m = json!({"code":code,"actors":["Test Actor"],"file":code,"bytes":4,"kind":"M","sub":"C","label":"test","directory":tmp.path(),"edition":key});
    a.db.execute(
        "insert into jobs(id,site,status,meta) values('x','Jable','done',?)",
        [m.to_string()],
    )?;
    let rule = json!({"kind":"actors","value":"test actor"});
    let mut v = json!({"ids":[],"rules":[rule]});
    assert!(
        exclusions::action(&mut a, "cleanup", v.clone())
            .await
            .is_err()
    );
    assert!(cache.join("0.ts").exists());
    v["confirmed"] = exclusions::action(&mut a, "cleanup-preview", v.clone()).await?;
    assert_eq!(exclusions::action(&mut a, "cleanup", v).await?, 1);
    assert!(
        !cache.exists()
            && !dir.join(format!("{code}.mp4")).exists()
            && dir.join("note.txt").exists()
    );
    drop(a);
    let mut a = app(&path)?;
    assert!(exclusions::excluded(&a.db, &json!({"code":code}))?);
    assert!(exclusions::excluded(
        &a.db,
        &json!({"actors":["Test Actor"]})
    )?);
    assert!(!exclusions::excluded(
        &a.db,
        &json!({"actors":["Test Actor B"]})
    )?);
    exclusions::action(&mut a, "unblock", rule).await?;
    assert!(!exclusions::excluded(&a.db, &m)?);
    let link = "https://jable.tv/videos/qa-123/";
    assert_eq!(a.add(link, "jable", "")?, 1);
    let id: String = a.db.query_row("select id from jobs", [], |r| r.get(0))?;
    let mut v = json!({"ids":[id],"rules":[]});
    v["confirmed"] = exclusions::action(&mut a, "cleanup-preview", v.clone()).await?;
    assert_eq!(exclusions::action(&mut a, "cleanup", v).await?, 1);
    assert_eq!(a.add(link, "jable", "")?, 1);
    Ok(())
}
