//! Docker and nerdctl backend (also Finch, Rancher Desktop, Colima, OrbStack, Lima: they all expose one of the two CLIs).
//! Both print one JSON object per line in their own field names. This turns that into the shapes the Podman views
//! already read, so the screens do not care which CLI is behind them.
use crate::i18n::tf;
use crate::podman::{engine, parse_bytes, query as run, query_partial, s, size_text, Engine};
use serde_json::{json, Value};
use std::collections::HashMap;

fn lines(out: &str) -> Vec<Value> {
    out.lines().filter_map(|l| serde_json::from_str(l.trim()).ok()).collect()
}

/// `<cmd> --format {{json .}}`: one JSON object per row.
fn list(args: &[&str]) -> Result<Vec<Value>, String> {
    let mut a = args.to_vec();
    a.extend(["--format", "{{json .}}"]);
    Ok(lines(&run(&a)?))
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// "2026-12-15 21:41:59 +0200 EET", "2026-12-15T21:41:59.123Z" or "...+02:00" -> unix seconds. Unparseable -> 0.
pub fn parse_time(t: &str) -> i64 {
    let b = t.trim();
    let n = |r: std::ops::Range<usize>| b.get(r).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(se)) = (n(0..4), n(5..7), n(8..10), n(11..13), n(14..16), n(17..19)) else { return 0 };
    // Days since 1970-01-01 (Howard Hinnant's civil-date algorithm).
    let (y, m) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let rest = b.get(19..).unwrap_or("").trim_start_matches(|c: char| c == '.' || c.is_ascii_digit()).trim_start();
    let off = match rest.chars().next() {
        Some(sign @ ('+' | '-')) => {
            let digits: Vec<i64> = rest[1..].chars().filter(char::is_ascii_digit).take(4).map(|c| c as i64 - 48).collect();
            let secs = if digits.len() == 4 { (digits[0] * 10 + digits[1]) * 3600 + (digits[2] * 10 + digits[3]) * 60 } else { 0 };
            if sign == '-' { -secs } else { secs }
        }
        _ => 0,
    };
    days * 86_400 + h * 3600 + mi * 60 + se - off
}

/// "Up 3 hours", "Up About an hour", "Up Less than a second (healthy)" -> seconds up. Not running -> None.
fn secs_up(status: &str) -> Option<i64> {
    let r = status.strip_prefix("Up ")?.to_lowercase();
    if r.starts_with("less than") { return Some(0); }
    let r = r.strip_prefix("about ").unwrap_or(&r);
    let mut w = r.split_whitespace();
    let n: i64 = match w.next()? { "a" | "an" => 1, x => x.parse().ok()? };
    let per = match w.next()?.trim_end_matches('s') {
        "second" => 1, "minute" => 60, "hour" => 3600, "day" => 86_400, "week" => 604_800, "month" => 2_592_000, "year" => 31_536_000,
        _ => return None,
    };
    Some(n * per)
}

/// "Exited (137) 3 hours ago" -> 137. Anything else (running, "Created") -> 0, like Podman's own ExitCode.
fn exit_code_of(status: &str) -> i64 {
    status.strip_prefix("Exited (").and_then(|r| r.split_once(')')).and_then(|(n, _)| n.parse().ok()).unwrap_or(0)
}

/// nerdctl has no State column; the Status text says the same thing.
fn state_of(status: &str) -> String {
    let l = status.to_lowercase();
    if l.starts_with("up") { return if l.contains("paused") { "paused" } else { "running" }.into(); }
    l.split_whitespace().next().unwrap_or("unknown").to_string()
}

/// "127.0.0.1:5432->5432/tcp, [::]:5432->5432/tcp, 0.0.0.0:18090-18092->80-82/udp, 8080/tcp" -> Podman's
/// [{host_ip, host_port, container_port, range, protocol}], IPv4/IPv6 duplicates merged (the first address stays). Unpublished ports are skipped.
fn ports_of(t: &str) -> Vec<Value> {
    // "80-82" -> (80, 3); "80" -> (80, 1)
    let span = |x: &str| { let (a, b) = x.split_once('-').unwrap_or((x, x)); let a = a.parse::<u64>().ok()?; Some((a, b.parse::<u64>().ok()?.checked_sub(a)? + 1)) };
    let mut out: Vec<Value> = vec![];
    for p in t.split(',') {
        let Some((host, cont)) = p.trim().split_once("->") else { continue };
        let (cont, proto) = cont.split_once('/').unwrap_or((cont, "tcp"));
        let (ip, host) = host.rsplit_once(':').unwrap_or(("", host));
        if let (Some((h, _)), Some((c, r))) = (span(host), span(cont)) {
            let mut port = json!({ "host_ip": "", "host_port": h, "container_port": c, "range": r, "protocol": proto });
            if out.iter().any(|o| ["host_port", "container_port", "range", "protocol"].iter().all(|k| o[k] == port[k])) { continue; }
            port["host_ip"] = ip.trim_matches(['[', ']']).into();
            out.push(port);
        }
    }
    out
}

/// "a=1,b=2" -> {"a":"1","b":"2"}. A comma inside a value splits it, which only matters for labels nobody groups by.
fn labels_of(t: &str) -> Value {
    Value::Object(t.split(',').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), Value::String(v.to_string()))).collect())
}

fn container(r: &Value) -> Value {
    let status = s(r, "Status");
    let state = match s(r, "State") { "" => state_of(status), x => x.to_string() };
    let started = if state == "running" { secs_up(status).map_or(0, |d| now() - d) } else { 0 };
    let name = s(r, "Names").split(',').next().unwrap_or("").trim_start_matches('/');
    json!({
        "Id": s(r, "ID"), "Names": [name], "Image": s(r, "Image"), "State": state, "Status": status,
        "Created": parse_time(s(r, "CreatedAt")), "StartedAt": started, "ExitCode": exit_code_of(status),
        "Ports": ports_of(s(r, "Ports")), "Labels": labels_of(s(r, "Labels")),
    })
}

/// Docker lists one row per tag; the views want one row per image with all its names. One pulled by digest has no tag, and its bare
/// repository would mean `:latest` to `run` and `rmi`: it is called `repo@sha256:...`.
fn images(rows: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    for r in rows {
        let id = s(r, "ID").trim_start_matches("sha256:").to_string();
        let (repo, tag) = (s(r, "Repository"), s(r, "Tag"));
        let name = match (repo, tag, s(r, "Digest")) {
            ("" | "<none>", ..) => None,
            (_, "" | "<none>", d) => d.starts_with("sha256:").then(|| format!("{repo}@{d}")),
            _ => Some(format!("{repo}:{tag}")),
        };
        match out.iter_mut().find(|o| o["Id"] == id.as_str()) {
            // --digests repeats a tag for each digest it has.
            Some(o) => { if let Some(n) = name && let Some(names) = o["Names"].as_array_mut() && !names.iter().any(|x| *x == n) { names.push(n.into()); } }
            None => out.push(json!({ "Id": id, "Names": name.into_iter().collect::<Vec<_>>(), "Size": parse_bytes(s(r, "Size")), "Created": parse_time(s(r, "CreatedAt")) })),
        }
    }
    out
}

/// `network ls` has no subnet column; one `network inspect` for all of them fills it in. It fails when one is gone by then, but still prints the rest.
fn networks(rows: &[Value]) -> Vec<Value> {
    let names: Vec<&str> = rows.iter().map(|r| s(r, "Name")).collect();
    let mut subnet: HashMap<String, String> = HashMap::new();
    if !names.is_empty() {
        let mut a = vec!["network", "inspect"];
        a.extend(&names);
        if let Ok(t) = query_partial(&a) && let Ok(Value::Array(v)) = serde_json::from_str::<Value>(&t) {
            for n in v {
                if let Some(sn) = n.pointer("/IPAM/Config/0/Subnet").and_then(Value::as_str) { subnet.insert(s(&n, "Name").to_string(), sn.to_string()); }
            }
        }
    }
    rows.iter().map(|r| {
        let name = s(r, "Name");
        let mut o = json!({ "id": s(r, "ID"), "name": name, "driver": s(r, "Driver") });
        if let Some(sn) = subnet.get(name) { o["subnets"] = json!([{ "subnet": sn }]); }
        o
    }).collect()
}

/// Renamed to the keys `parse_stats` reads.
fn stats(rows: &[Value]) -> Value {
    Value::Array(rows.iter().map(|r| json!({
        "id": s(r, "ID").chars().take(12).collect::<String>(),
        "cpu_percent": s(r, "CPUPerc"), "mem_usage": s(r, "MemUsage"), "mem_percent": s(r, "MemPerc"),
        "net_io": s(r, "NetIO"), "block_io": s(r, "BlockIO"), "pids": s(r, "PIDs"),
    })).collect())
}

/// Docker reports totals only: no free memory or CPU load, so the System page shows plain numbers instead of meters.
fn info() -> Result<Value, String> {
    let i: Value = serde_json::from_str(&run(&["info", "--format", "{{json .}}"])?).map_err(|e| tf!("bad JSON from {cli}: {error}", cli = engine().cli(), error = e))?;
    // An engine that cannot be reached can still be exit 0, with zeros for every number.
    if let Some(e) = i.pointer("/ServerErrors/0").and_then(Value::as_str) { return Err(e.into()); }
    Ok(json!({
        "host": {
            "cpus": i["NCPU"], "memTotal": i["MemTotal"], "ociRuntime": { "name": i["DefaultRuntime"] }, "cgroupVersion": i["CgroupVersion"],
            "distribution": { "distribution": i["OperatingSystem"], "version": i["OSVersion"] }, "arch": i["Architecture"], "kernel": i["KernelVersion"],
        },
        "store": { "graphRoot": i["DockerRootDir"] },
    }))
}

/// nerdctl before 2.4 has no `system df`: an empty table there, not an error.
fn df() -> Result<Value, String> {
    let num = |t: &str| t.trim().parse::<u64>().unwrap_or(0);
    let rows = list(&["system", "df"]).or_else(|e| if engine() == Engine::Nerdctl { Ok(vec![]) } else { Err(e) })?;
    Ok(Value::Array(rows.iter().map(|r| json!({
        "Type": s(r, "Type"), "Active": num(s(r, "Active")), "Total": num(s(r, "TotalCount")),
        "RawSize": parse_bytes(s(r, "Size")), "Reclaimable": size_text(s(r, "Reclaimable")),
    })).collect()))
}

/// Same calls the Podman backend makes, answered from Docker or nerdctl in Podman's shapes.
pub fn query(args: &[&str]) -> Result<Value, String> {
    Ok(match args {
        ["ps", ..] => Value::Array(list(&["ps", "-a", "--no-trunc"])?.iter().map(container).collect()),
        ["images", ..] => {
            let mut rows = list(&["images", "--digests", "--no-trunc"])?;
            // Docker 29 leaves untagged images out unless asked for them (-a would add every build layer).
            if engine() == Engine::Docker { rows.extend(list(&["images", "--no-trunc", "--filter", "dangling=true"]).unwrap_or_default()); }
            Value::Array(images(&rows))
        }
        ["volume", "ls", ..] => Value::Array(list(&["volume", "ls"])?),
        ["network", "ls", ..] => Value::Array(networks(&list(&["network", "ls"])?)),
        ["pod", ..] | ["machine", ..] => Value::Array(vec![]),
        ["info", ..] => info()?,
        ["system", "df", ..] => df()?,
        ["stats", ..] => stats(&list(&["stats", "--no-stream"])?),
        _ => {
            let t = run(args)?;
            if t.is_empty() { json!([]) } else { serde_json::from_str(&t).map_err(|e| tf!("bad JSON from {cli}: {error}", cli = engine().cli(), error = e))? }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Lines recorded from Docker CLI 29.10 (docker ps / stats --format '{{json .}}').
    const PS: &str = r#"{"Command":"\"/venv/bin/python /a…\"","CreatedAt":"2026-12-19 11:33:53 +0200 EET","ID":"d6d2349368cc","Image":"localhost/food-tracker-collector:latest","Labels":"com.docker.compose.project=foodtracker,com.docker.compose.service=collector","Names":"food-tracker-collector","Ports":"127.0.0.1:5432-\u003e5432/tcp, [::]:5432-\u003e5432/tcp","State":"running","Status":"Up 2 hours"}"#;
    const STATS: &str = r#"{"BlockIO":"15.6MB / 28.7kB","CPUPerc":"1.50%","Container":"d6d2349368cc5691a101b925dc27f82b174b29f67f89cbfe166446d85b08b94e","ID":"d6d2349368cc","MemPerc":"0.06%","MemUsage":"8.809MiB / 15.47GiB","Name":"food-tracker-collector","NetIO":"53.7kB / 6.61kB","PIDs":"1"}"#;

    #[test]
    fn times_are_unix_seconds() {
        assert_eq!(parse_time("1970-01-02 00:00:00 +0000 UTC"), 86_400);
        assert_eq!(parse_time("1970-01-02 00:00:00 +0200 EET"), 86_400 - 7200);
        assert_eq!(parse_time("1970-01-02T00:00:00.123456789Z"), 86_400);
        assert_eq!(parse_time("1970-01-02T00:00:00-05:30"), 86_400 + 19_800);
        assert_eq!(parse_time("2026-12-19 11:33:53 +0200 EET"), 1_797_672_833);
        assert_eq!(parse_time("nonsense"), 0);
    }

    #[test]
    fn uptime_text() {
        assert_eq!(secs_up("Up 3 hours"), Some(10_800));
        assert_eq!(secs_up("Up About an hour (healthy)"), Some(3600));
        assert_eq!(secs_up("Up Less than a second"), Some(0));
        assert_eq!(secs_up("Up 2 days"), Some(172_800));
        assert_eq!(secs_up("Exited (0) 3 hours ago"), None);
        assert_eq!(state_of("Exited (0) 3 hours ago"), "exited");
        assert_eq!((exit_code_of("Exited (137) 3 hours ago"), exit_code_of("Exited (1) 2 seconds ago"), exit_code_of("Up 3 hours"), exit_code_of("Created")), (137, 1, 0, 0));
        assert_eq!(state_of("Up 5 minutes (Paused)"), "paused");
    }

    #[test]
    fn container_has_the_shape_the_views_read() {
        let c = container(&serde_json::from_str(PS).unwrap());
        assert_eq!(c["Names"][0], "food-tracker-collector");
        assert_eq!(c["State"], "running");
        assert_eq!(c["ExitCode"], 0);
        assert_eq!(c["Labels"]["com.docker.compose.project"], "foodtracker");
        assert_eq!(crate::podman::ports(&c), "5432:5432"); // IPv4 and IPv6 rows merged
        assert_eq!(c["Created"], 1_797_672_833);
        assert!(c["StartedAt"].as_i64().unwrap() > 0);
    }

    #[test]
    fn health_comes_out_of_the_status() {
        let h = |status: &str| crate::podman::health(&container(&json!({ "Names": "x", "Status": status })));
        assert_eq!([h("Up 7 seconds (healthy)"), h("Up About an hour (unhealthy)"), h("Up 6 seconds (health: starting)"), h("Up 5 minutes (starting)")], [Some("healthy"), Some("unhealthy"), Some("starting"), Some("starting")]);
        for x in ["Up 5 seconds", "Up", "Up 5 seconds (Paused)", "Restarting (3) 1 second ago", "Exited (0) 3 hours ago", "Created", ""] { assert_eq!(h(x), None, "{x}"); }
    }

    #[test]
    fn port_ranges_and_protocols() {
        let p = |t: &str| crate::podman::ports(&json!({ "Ports": ports_of(t) }));
        assert_eq!(p("0.0.0.0:18090-18092->80-82/tcp, [::]:18090-18092->80-82/tcp"), "18090-18092:80-82");
        assert_eq!(p("0.0.0.0:53->53/tcp, 0.0.0.0:53->53/udp"), "53:53, 53:53/udp");
        assert_eq!(p("127.0.0.1:5432->5432/tcp, 8080/tcp"), "5432:5432");
        let ips = |t: &str| ports_of(t).iter().map(|p| s(p, "host_ip").to_string()).collect::<Vec<_>>();
        assert_eq!(ips("127.0.0.1:5432->5432/tcp, 0.0.0.0:80->80/tcp, [::]:80->80/tcp, :::81->81/tcp, [fd00::5]:82->82/tcp, 192.168.1.5:83->83/udp"), ["127.0.0.1", "0.0.0.0", "::", "fd00::5", "192.168.1.5"]);
        // Podman's own shape: range is the count of ports
        assert_eq!(crate::podman::ports(&json!({ "Ports": [{ "host_ip": "", "host_port": 9000, "container_port": 80, "range": 3, "protocol": "udp" }] })), "9000-9002:80-82/udp");
    }

    #[test]
    fn images_merge_tags_of_one_id() {
        let rows = lines(
            "{\"ID\":\"sha256:aaa\",\"Repository\":\"postgres\",\"Tag\":\"17\",\"Size\":\"479MB\",\"CreatedAt\":\"2026-11-24 06:30:34 +0200 EET\"}\n\
             {\"ID\":\"sha256:aaa\",\"Repository\":\"postgres\",\"Tag\":\"latest\",\"Size\":\"479MB\",\"CreatedAt\":\"2026-11-24 06:30:34 +0200 EET\"}\n\
             {\"ID\":\"sha256:bbb\",\"Repository\":\"<none>\",\"Tag\":\"<none>\",\"Size\":\"1.5GiB\",\"CreatedAt\":\"\"}",
        );
        let i = images(&rows);
        assert_eq!(i.len(), 2);
        assert_eq!(i[0]["Id"], "aaa");
        assert_eq!(i[0]["Names"], json!(["postgres:17", "postgres:latest"]));
        assert_eq!(i[0]["Size"], 479_000_000u64);
        assert_eq!(i[1]["Names"], json!([]));
    }

    #[test]
    fn an_image_without_a_tag_is_named_by_its_digest() {
        let row = |id: &str, tag: &str, digest: &str| json!({ "ID": id, "Repository": "postgres", "Tag": tag, "Digest": digest });
        // --digests: a tag is repeated for each digest, a digest without a tag has its own row.
        let i = images(&[row("a", "17", "sha256:1"), row("a", "17", "sha256:2"), row("b", "<none>", "sha256:3"), row("c", "<none>", "<none>"), row("d", "<none>", "")]);
        assert_eq!(i.iter().map(|i| i["Names"].clone()).collect::<Vec<_>>(), [json!(["postgres:17"]), json!(["postgres@sha256:3"]), json!([]), json!([])], "never a bare \"postgres\": that is :latest");
    }

    #[test]
    fn stats_feed_the_existing_parser() {
        let st = crate::podman::parse_stats(&stats(&lines(STATS)));
        assert_eq!(st.len(), 1);
        assert_eq!(st[0].id, "d6d2349368cc");
        assert_eq!(st[0].pids, 1);
        assert!((st[0].cpu - 1.5).abs() < 1e-9);
        assert_eq!(st[0].mem, (8.809 * 1_048_576.0) as u64);
    }
}
