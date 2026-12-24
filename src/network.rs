use super::*;
use reqwest::Client;
use tokio::process::{Child, Command};
pub const USER_AGENT: &str = concat!("AVD/", env!("CARGO_PKG_VERSION"));
const CHECK_URL: &str = "https://www.gstatic.com/generate_204";

pub fn status_line(response: &reqwest::Response) -> String {
    let code = response.status().as_u16();
    match response.version() {
        reqwest::Version::HTTP_2 => format!("HTTP/2 {code}"),
        version => format!("{version:?} {code}"),
    }
}

pub fn error_message(error: anyhow::Error) -> String {
    let Some(e) = error.downcast_ref::<reqwest::Error>() else {
        return error.to_string();
    };
    if e.is_timeout() {
        return "请求超时".into();
    }
    if e.is_connect() {
        return "连接失败，请检查代理地址和网络".into();
    }
    if e.is_redirect() {
        return "页面重定向失败".into();
    }
    if e.is_decode() || e.is_body() {
        return "读取响应正文失败".into();
    }
    "发送请求失败".into()
}

async fn probe(
    name: &str,
    page: Option<&str>,
    check: impl Future<Output = Result<String>>,
) -> Value {
    let start = std::time::Instant::now();
    let result = tokio::time::timeout(Duration::from_secs(15), check).await;
    let (ok, message) = match result {
        Ok(Ok(message)) => (true, message),
        Ok(Err(e)) => (false, error_message(e)),
        Err(_) => (false, "连接超时".into()),
    };
    json!({"name":name,"page":page,"ok":ok,"message":message,"ms":start.elapsed().as_millis()})
}

pub async fn test(client: &Client) -> Value {
    let transport = probe("HTTPS 连通性", None, async {
        let response = client.get(CHECK_URL).send().await?;
        let status = status_line(&response);
        ensure!(
            response.status() == StatusCode::NO_CONTENT,
            "{status} · 检测地址响应异常"
        );
        Ok(format!("{status} · 连接成功"))
    });
    let category = |name, url| {
        probe(name, Some(url), async move {
            let catalog = sites::scan(client, url).await?;
            Ok(format!(
                "{} · 识别到 {} 个影片链接",
                catalog.status,
                catalog.links.len()
            ))
        })
    };
    let (https, jable, getav) = tokio::join!(
        transport,
        category("Jable", sites::JABLE),
        category("GetAV", sites::GETAV)
    );
    json!([https, jable, getav])
}

#[derive(Deserialize)]
pub struct Trial {
    pub mode: String,
    #[serde(default)]
    pub proxy: String,
    #[serde(default)]
    pub node: String,
    pub timeout: Option<u64>,
    pub preview: Option<String>,
}

// 预览只借用节点列表。临时代理仅在测试期间存活，不能替换下载器的连接。
pub async fn trial(state: &Shared, selection: Option<Trial>) -> Result<Value> {
    let app = state.lock().await;
    let mut c = app.c.clone();
    let mut preview = None;
    if let Some(s) = selection {
        c.mode = s.mode;
        if c.mode == "external" {
            c.proxy = s.proxy;
        }
        if c.mode == "internal" {
            c.node = s.node;
        }
        c.timeout = s.timeout.unwrap_or(c.timeout);
        preview = s.preview;
    }
    ensure!((5..=300).contains(&c.timeout), "超时范围为 5 至 300 秒");
    let (cached, reconnect) = app.network_plan(&mut c, preview.as_deref())?;
    let active = app.net.client.clone();
    drop(app);
    if !reconnect {
        return Ok(test(&active).await);
    }
    let temporary = open(&c, cached).await?;
    Ok(test(&temporary.client).await)
}

impl App {
    pub fn network_plan(
        &self,
        c: &mut Config,
        preview_id: Option<&str>,
    ) -> Result<(Option<Arc<Subscription>>, bool)> {
        let cached = if let Some(id) = preview_id {
            let preview = self
                .preview
                .as_ref()
                .filter(|s| s.id == id && c.mode == "internal")
                .ok_or_else(|| anyhow::anyhow!("节点列表已更新，请重新加载节点"))?;
            c.subscription.clone_from(&preview.source);
            Some(preview.clone())
        } else {
            if c.subscription == "••••••" {
                c.subscription.clone_from(&self.c.subscription);
            }
            self.net.subscription.clone()
        };
        let reconnect = preview_id.is_some()
            || self.net.offline
            || c.mode != self.c.mode
            || c.proxy != self.c.proxy
            || c.subscription != self.c.subscription
            || c.node != self.c.node
            || c.timeout != self.c.timeout;
        Ok((cached, reconnect))
    }
}

pub struct Net {
    pub offline: bool,
    pub client: Client,
    pub proxy: String,
    pub subscription: Option<Arc<Subscription>>,
    child: Option<Child>,
}

fn is_notice(name: &str) -> bool {
    name.starts_with("剩余流量")
        || (name.contains("重置") && name.contains("剩余"))
        || name.contains("到期时间")
        || name.contains("套餐到期")
        || (name.contains("更新") && (name.contains("官网") || name.contains("订阅")))
}

impl Net {
    pub fn uses_core(&self) -> bool {
        self.child.is_some()
    }
}
async fn start_core(mut profile: Value) -> Result<(String, Option<Child>)> {
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))?
        .local_addr()?
        .port();
    profile["mixed-port"] = json!(port);
    profile["bind-address"] = json!("127.0.0.1");
    profile["allow-lan"] = json!(false);
    profile["mode"] = json!("rule");
    let temporary = tempfile::tempdir_in("library")?;
    let file = temporary.path().join("proxy.yaml");
    fs::write(&file, serde_yaml::to_string(&profile)?)?;
    let bin = env::current_exe()?.with_file_name(format!("concord{}", env::consts::EXE_SUFFIX));
    let mut process = Command::new(bin)
        .args(["run", "-c"])
        .arg(&file)
        .kill_on_drop(true)
        .spawn()?;
    let mut child = None;
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if process.try_wait()?.is_some() {
            break;
        }
        if tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_ok()
        {
            child = Some(process);
            break;
        }
    }
    temporary.close()?;
    ensure!(child.is_some(), "Concord 启动失败，请检查节点配置");
    Ok((format!("http://127.0.0.1:{port}"), child))
}

async fn external(address: &str) -> Result<(String, Option<Child>)> {
    let url = reqwest::Url::parse(address.trim())?;
    if url.scheme() == "http" {
        return Ok((url.to_string(), None));
    }
    ensure!(url.scheme() == "socks5", "外部代理支持 HTTP 或 SOCKS5");
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && matches!(url.path(), "" | "/")
            && url.query().is_none()
            && url.fragment().is_none(),
        "请填写不含账号和密码的 SOCKS5 地址"
    );
    let host = url
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("请填写代理主机"))?
        .trim_matches(['[', ']']);
    let port = url
        .port()
        .filter(|p| *p != 0)
        .ok_or_else(|| anyhow::anyhow!("请填写代理端口"))?;
    start_core(json!({
        "proxies":[{"name":"AVD_SOCKS","type":"socks5","server":host,"port":port}],
        "rules":["MATCH,AVD_SOCKS"]
    }))
    .await
}

pub struct Subscription {
    pub id: String,
    pub source: String,
    pub nodes: Vec<String>,
    proxies: Vec<serde_yaml::Value>,
}

async fn fetch_subscription(url: &reqwest::Url, http1: bool) -> reqwest::Result<String> {
    let mut client = Client::builder()
        .user_agent("clash.meta")
        .https_only(true)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(15));
    if http1 {
        client = client.http1_only();
    }
    client
        .build()?
        .get(url.clone())
        .send()
        .await?
        .error_for_status()?
        .text()
        .await
}

async fn download_subscription(source: &str) -> Result<String> {
    let url = reqwest::Url::parse(source).map_err(|_| anyhow::anyhow!("订阅地址格式有误"))?;
    let first = fetch_subscription(&url, false).await;
    let result = match first {
        Err(e)
            if e.status()
                .is_none_or(|s| s.is_server_error() || s == StatusCode::REQUEST_TIMEOUT) =>
        {
            fetch_subscription(&url, true).await
        }
        other => other,
    };
    result.map_err(|e| {
        if let Some(status) = e.status() {
            return anyhow::anyhow!(
                "订阅服务返回 HTTP {}，请检查订阅地址和有效期",
                status.as_u16()
            );
        }
        let reason = if e.is_timeout() {
            "请求超时"
        } else if e.is_connect() {
            "无法连接订阅服务器"
        } else if e.is_redirect() {
            "重定向失败"
        } else {
            "网络传输中断"
        };
        anyhow::Error::new(e.without_url()).context(format!(
            "下载订阅失败，{reason}。已重试一次，可稍后重试或粘贴 Clash YAML"
        ))
    })
}

impl Subscription {
    pub async fn load(source: &str) -> Result<Arc<Self>> {
        let source = source.trim();
        ensure!(!source.is_empty(), "请输入 HTTPS 订阅地址或 Clash YAML");
        ensure!(!source.starts_with("http://"), "订阅地址需要使用 HTTPS");
        let content = if source.starts_with("https://") {
            download_subscription(source).await?
        } else {
            source.to_owned()
        };
        let mut yaml: serde_yaml::Value = serde_yaml::from_str(&content)
            .map_err(|_| anyhow::anyhow!("无法解析订阅，请检查 Clash YAML 格式"))?;
        let mut proxies = yaml
            .get_mut("proxies")
            .and_then(serde_yaml::Value::as_sequence_mut)
            .map(std::mem::take)
            .ok_or_else(|| anyhow::anyhow!("订阅中缺少 proxies 节点列表，请使用 Clash 订阅地址"))?;
        proxies.retain(|p| {
            p["name"]
                .as_str()
                .is_some_and(|name| !name.trim().is_empty() && !is_notice(name))
        });
        let nodes: Vec<_> = proxies
            .iter()
            .filter_map(|p| p["name"].as_str().map(str::to_owned))
            .collect();
        ensure!(!nodes.is_empty(), "订阅没有可用节点，请检查订阅是否到期");
        Ok(Arc::new(Self {
            id: Uuid::new_v4().to_string(),
            source: source.to_owned(),
            nodes,
            proxies,
        }))
    }

    fn profile(&self, node: &str) -> Result<Value> {
        let mut profile = json!({"proxies": self.proxies});
        let target = if node.is_empty() {
            profile["proxy-groups"] = json!([{"name":"AVD_AUTO","type":"url-test","proxies":self.nodes,"url":CHECK_URL,"interval":300}]);
            "AVD_AUTO"
        } else {
            ensure!(
                self.nodes.iter().any(|n| n == node),
                "订阅中没有所选节点，请重新选择"
            );
            node
        };
        profile["rules"] = json!([format!("MATCH,{target}")]);
        Ok(profile)
    }
}

pub async fn open(c: &Config, cached: Option<Arc<Subscription>>) -> Result<Net> {
    let mut subscription = None;
    let mut builder = Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(c.timeout))
        .read_timeout(Duration::from_secs(c.timeout))
        .user_agent(USER_AGENT);
    let (proxy, child) = match c.mode.as_str() {
        "direct" => (String::new(), None),
        "external" => external(&c.proxy).await?,
        "internal" => {
            let loaded = match cached.filter(|s| s.source == c.subscription.trim()) {
                Some(s) => s,
                None => Subscription::load(&c.subscription).await?,
            };
            let core = start_core(loaded.profile(&c.node)?).await?;
            subscription = Some(loaded);
            core
        }
        _ => anyhow::bail!("代理模式无效"),
    };
    if !proxy.is_empty() {
        builder = builder.proxy(reqwest::Proxy::all(&proxy)?)
    }
    Ok(Net {
        offline: false,
        client: builder.build()?,
        proxy,
        subscription,
        child,
    })
}

pub fn offline() -> Result<Net> {
    Ok(Net {
        offline: true,
        client: Client::builder()
            .proxy(reqwest::Proxy::all("http://127.0.0.1:1")?)
            .build()?,
        proxy: String::new(),
        subscription: None,
        child: None,
    })
}
