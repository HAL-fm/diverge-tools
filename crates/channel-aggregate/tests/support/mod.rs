//! The scenario table, built into this crate's inputs, and the answer this crate gives.
//!
//! `tests/vectors/scenarios.json` is the shared input: the driver kept outside this repository read
//! the same table and drove the reference implementation over it, and `tests/vectors/reference.json`
//! records what each side answered. Nothing here decides what the right answer is - it only asks
//! this crate the same question the reference was asked.
//!
//! Compiled into each test binary, so an item used by only one of them looks dead to the others; the
//! whole module is test scaffolding and none of it ships.
#![allow(dead_code)]

use serde_json::{Value, json};

use channel_aggregate::{
    Author, Backend, BridgeId, BridgeReport, BridgeState, Channel, ChannelId, ChannelSource,
    Community, Epistemic, Filters, HealthSnapshot, Instant, Name, OnUnavailable, Post, PostId,
    RoutePolicy, SourceId, SourceType, Tag, Timeline,
};

/// Read one vectors file.
pub fn load(name: &str) -> Value {
    let path = format!("{}/tests/vectors/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).expect("a vectors file");
    serde_json::from_str(&text).expect("valid json")
}

/// The answer this crate gives to one scenario.
pub fn answer(case: &Value) -> Value {
    match text(case, "kind") {
        "aggregate" => answer_aggregate(case),
        "dispatch" => answer_dispatch(case),
        "health" => answer_health(case),
        other => panic!("unknown scenario kind: {other}"),
    }
}

fn answer_aggregate(case: &Value) -> Value {
    let channel = channel_of(case);
    let timeline = Timeline::aggregate(&channel, &snapshot_of(case), &posts_of(case));

    let ids = timeline
        .entries()
        .iter()
        .map(|entry| entry.post().id().as_str())
        .collect::<Vec<&str>>();
    let contents = timeline
        .entries()
        .iter()
        .map(|entry| entry.post().content())
        .collect::<Vec<&str>>();
    let annotated = timeline
        .entries()
        .iter()
        .filter(|entry| entry.is_annotated())
        .map(|entry| entry.post().id().as_str())
        .collect::<Vec<&str>>();
    let omitted = timeline
        .omissions()
        .iter()
        .map(|omission| omission.source().as_str())
        .collect::<Vec<&str>>();

    json!({
        "ids": ids,
        "contents": contents,
        "annotated": annotated,
        "omitted": omitted,
    })
}

fn answer_dispatch(case: &Value) -> Value {
    let plan = channel_of(case).dispatch(&snapshot_of(case));

    let routes = plan
        .routes()
        .iter()
        .map(|route| {
            let destination = match route.fallback_to() {
                Some(_) => Some("native".to_owned()),
                None => route
                    .target()
                    .backend()
                    .map(|backend| backend.as_str().to_owned()),
            };
            json!({
                "source": route.source().as_str(),
                "outcome": route.code(),
                "destination": destination,
                "refused": route.refusal().map(|refusal| refusal.code()),
            })
        })
        .collect::<Vec<Value>>();

    json!({
        "routes": routes,
        "warnings": plan.warnings().len(),
        "excluded": plan.excluded().len(),
    })
}

fn answer_health(case: &Value) -> Value {
    let summary = channel_of(case).health(&snapshot_of(case));

    let healthy = summary
        .healthy()
        .iter()
        .map(SourceId::as_str)
        .collect::<Vec<&str>>();
    let degraded = summary
        .degraded()
        .iter()
        .map(|report| report.bridge().as_str())
        .collect::<Vec<&str>>();
    let offline = summary
        .offline()
        .iter()
        .map(|report| report.bridge().as_str())
        .collect::<Vec<&str>>();
    let unmeasured = summary
        .unmeasured()
        .iter()
        .map(|report| report.bridge().as_str())
        .collect::<Vec<&str>>();

    json!({
        "status": summary.status().as_str(),
        "healthy": healthy,
        "degraded": degraded,
        "offline": offline,
        "unmeasured": unmeasured,
    })
}

fn channel_of(case: &Value) -> Channel {
    let sources = case["channel"]["sources"]
        .as_array()
        .expect("a source list")
        .iter()
        .map(source_of)
        .collect();
    Channel::new(
        ChannelId::parse(text(&case["channel"], "id")).expect("a channel id"),
        Name::parse(text(&case["channel"], "name")).expect("a channel name"),
        sources,
    )
    .expect("a well formed channel")
}

fn source_of(spec: &Value) -> ChannelSource {
    let kind = match text(spec, "kind") {
        "federated" => SourceType::Federated,
        "shadow" => SourceType::Shadow,
        "stream" => SourceType::Stream,
        "agent_trace" => SourceType::AgentTrace,
        other => panic!("unknown source kind: {other}"),
    };
    let on_unavailable = match text(spec, "on_unavailable") {
        "drop" => OnUnavailable::Drop,
        "annotate" => OnUnavailable::Annotate,
        other => panic!("unknown policy: {other}"),
    };
    let route = match text(&spec["route"], "policy") {
        "reroute" => RoutePolicy::rerouting(
            Backend::parse(text(&spec["route"], "native")).expect("a backend"),
        ),
        "refuse" => RoutePolicy::Refuse,
        other => panic!("unknown route policy: {other}"),
    };
    let mut source = ChannelSource::new(
        SourceId::parse(text(spec, "id")).expect("a source id"),
        Name::parse(text(spec, "name")).expect("a source name"),
        kind,
        on_unavailable,
        route,
    );
    if let Some(backend) = optional_text(spec, "backend") {
        source = source.of_backend(Backend::parse(backend).expect("a backend"));
    }
    if let Some(bridge) = optional_text(spec, "bridge") {
        source = source.through(BridgeId::parse(bridge).expect("a bridge"));
    }
    if let Some(community) = optional_text(spec, "community") {
        source = source.in_community(Community::parse(community).expect("a community"));
    }
    source = source.filtered_by(filters_of(spec));
    if !spec["active"].as_bool().expect("active") {
        source = source.inactive();
    }
    source
}

fn filters_of(spec: &Value) -> Filters {
    let mut filters = Filters::none();
    let tags = texts(spec, "tags")
        .into_iter()
        .map(|tag| Tag::parse(tag).expect("a tag"))
        .collect::<Vec<Tag>>();
    if !tags.is_empty() {
        filters = filters.tagging(tags);
    }
    if spec["min_score"].is_i64() {
        filters = filters.scoring_at_least(spec["min_score"].as_i64().expect("a score"));
    }
    let states = texts(spec, "epistemic")
        .into_iter()
        .map(epistemic_of)
        .collect::<Vec<Epistemic>>();
    if !states.is_empty() {
        filters = filters.asserting(states);
    }
    if spec["bots_only"].as_bool().expect("bots_only") {
        filters = filters.bots_only();
    }
    filters
}

fn epistemic_of(name: &str) -> Epistemic {
    match name {
        "hypothesis" => Epistemic::Hypothesis,
        "contested" => Epistemic::Contested,
        "corroborated" => Epistemic::Corroborated,
        "crystallized" => Epistemic::Crystallized,
        other => panic!("unknown epistemic state: {other}"),
    }
}

fn posts_of(case: &Value) -> Vec<Post> {
    case["posts"]
        .as_array()
        .expect("a post list")
        .iter()
        .map(post_of)
        .collect()
}

fn post_of(spec: &Value) -> Post {
    let mut post = Post::new(
        PostId::parse(text(spec, "id")).expect("a post id"),
        Backend::parse(text(spec, "backend")).expect("a backend"),
        Author::parse(text(spec, "author")).expect("an author"),
        text(spec, "content"),
        Instant::from_seconds(spec["at"].as_i64().expect("an instant")),
    )
    .expect("a post");
    if let Some(bridge) = optional_text(spec, "bridge") {
        post = post.through(BridgeId::parse(bridge).expect("a bridge"));
    }
    if let Some(title) = optional_text(spec, "title") {
        post = post.titled(title).expect("a title");
    }
    if let Some(url) = optional_text(spec, "url") {
        post = post.linking(url).expect("a url");
    }
    if let Some(community) = optional_text(spec, "community") {
        post = post.in_community(Community::parse(community).expect("a community"));
    }
    post = post.with_tags(
        texts(spec, "tags")
            .into_iter()
            .map(|tag| Tag::parse(tag).expect("a tag"))
            .collect(),
    );
    post = post.scored(spec["score"].as_i64().expect("a score"));
    if spec["bot"].as_bool().expect("bot") {
        post = post.by_bot();
    }
    if let Some(state) = optional_text(spec, "epistemic") {
        post = post.asserting(epistemic_of(state));
    }
    post
}

fn snapshot_of(case: &Value) -> HealthSnapshot {
    let reports = case["snapshot"]
        .as_array()
        .expect("a snapshot")
        .iter()
        .map(|reading| {
            let bridge = BridgeId::parse(text(reading, "bridge")).expect("a bridge");
            let state = match text(reading, "state") {
                "healthy" => BridgeState::Healthy,
                "degraded" => BridgeState::Degraded,
                "offline" => BridgeState::Offline,
                "unmeasured" => BridgeState::Unmeasured,
                other => panic!("unknown bridge state: {other}"),
            };
            match optional_text(reading, "note") {
                Some(note) => BridgeReport::new(bridge, state)
                    .noted(note)
                    .expect("a note"),
                None => BridgeReport::new(bridge, state),
            }
        })
        .collect();
    HealthSnapshot::new(reports).expect("a snapshot")
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().expect("a string field")
}

fn optional_text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value[key].as_str()
}

fn texts<'a>(value: &'a Value, key: &str) -> Vec<&'a str> {
    value[key]
        .as_array()
        .expect("a string list")
        .iter()
        .map(|item| item.as_str().expect("a string"))
        .collect()
}

/// The instant every fixture is offset from: 2026-03-20T10:00:00Z.
pub const BASE: i64 = 1_774_000_800;

pub fn at(offset: i64) -> Instant {
    Instant::from_seconds(BASE + offset)
}

pub fn tag(name: &str) -> Tag {
    Tag::parse(name).expect("a tag")
}

pub fn backend(name: &str) -> Backend {
    Backend::parse(name).expect("a backend")
}

pub fn bridge(name: &str) -> BridgeId {
    BridgeId::parse(name).expect("a bridge")
}

pub fn community(name: &str) -> Community {
    Community::parse(name).expect("a community")
}

pub fn source_id(name: &str) -> SourceId {
    SourceId::parse(name).expect("a source id")
}

pub fn name(text: &str) -> Name {
    Name::parse(text).expect("a name")
}

/// A post with a body of its own, published at an offset from [`BASE`].
pub fn post(id: &str, offset: i64) -> Post {
    Post::new(
        PostId::parse(id).expect("a post id"),
        backend("microblog"),
        Author::parse("ana@node-a").expect("an author"),
        &format!("{id} body"),
        at(offset),
    )
    .expect("a post")
}

/// A post on another backend, published at an offset from [`BASE`].
pub fn post_on(id: &str, backend_name: &str, offset: i64) -> Post {
    Post::new(
        PostId::parse(id).expect("a post id"),
        backend(backend_name),
        Author::parse("ana@node-a").expect("an author"),
        &format!("{id} body"),
        at(offset),
    )
    .expect("a post")
}

/// A federated source over `microblog`, with the two policies the caller is not allowed to omit.
pub fn source(id: &str, on_unavailable: OnUnavailable, route: RoutePolicy) -> ChannelSource {
    ChannelSource::new(
        source_id(id),
        Name::parse(&format!("Source {id}")).expect("a name"),
        SourceType::Federated,
        on_unavailable,
        route,
    )
}

pub fn channel(id: &str, sources: Vec<ChannelSource>) -> Channel {
    Channel::new(
        ChannelId::parse(id).expect("a channel id"),
        Name::parse("Fixture channel").expect("a name"),
        sources,
    )
    .expect("a channel")
}

pub fn reading(name: &str, state: BridgeState, note: &str) -> BridgeReport {
    BridgeReport::new(bridge(name), state)
        .noted(note)
        .expect("a note")
}

pub fn snapshot(readings: Vec<BridgeReport>) -> HealthSnapshot {
    HealthSnapshot::new(readings).expect("a snapshot")
}
