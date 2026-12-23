use super::*;
use crate::config::DaemonConfig;

fn cost(value: f64) -> StampCost {
    StampCost::from_cost(value).expect("finite cost")
}

#[test]
fn defaults_generate_every_stamp_and_enforce_nothing() {
    let policy = DaemonConfig::from_toml("display_name = 'node'").expect("config").stamps;
    assert_eq!(policy, StampPolicyConfig::default());
    assert!(!policy.enforce_stamps);
    assert!(policy.stamp_destinations && policy.stamp_prs && policy.stamp_lrs);
    assert!(policy.always_stamps_link_requests());
    assert_eq!(policy.destination_cost, cost(23.5));
    assert_eq!(policy.destination_value, cost(25.0));
    assert_eq!(policy.pr_cost, cost(15.8));
    assert_eq!(policy.pr_value, cost(15.8));
    assert_eq!(policy.lr_stamp_timeout, Duration::from_secs(15));
    assert!(policy.ignored.is_empty());
}

#[test]
fn upstream_key_names_parse_with_fractional_costs() {
    let policy = StampPolicyConfig::from_toml(
        r#"
[stamps]
enforce_stamps = true
stamp_destinations = false
stamp_prs = false
stamp_lrs = true
always_stamp_lrs = false
destination_cost = 8.5
destination_value = 9.25
pr_cost = 4
pr_value = 6.5
lr_stamp_timeout = 2.5
"#,
    )
    .expect("parse");
    assert!(policy.enforce_stamps);
    assert!(!policy.stamp_destinations && !policy.stamp_prs);
    assert!(policy.stamp_lrs && !policy.always_stamps_link_requests());
    assert_eq!(policy.destination_cost, cost(8.5));
    assert_eq!(policy.destination_value, cost(9.25));
    assert_eq!(policy.pr_cost, cost(4.0));
    assert_eq!(policy.pr_value, cost(6.5));
    assert_eq!(policy.lr_stamp_timeout, Duration::from_millis(2500));
}

#[test]
fn integer_costs_are_accepted_like_floats() {
    let policy = StampPolicyConfig::from_toml("[stamps]\ndestination_cost = 23").expect("parse");
    assert_eq!(policy.destination_cost, cost(23.0));
}

#[test]
fn always_stamping_link_requests_needs_link_request_stamping() {
    let policy =
        StampPolicyConfig::from_toml("[stamps]\nstamp_lrs = false\nalways_stamp_lrs = true")
            .expect("parse");
    assert!(!policy.always_stamps_link_requests());
}

#[test]
fn costs_and_timeouts_are_clamped_like_upstream() {
    let policy = StampPolicyConfig::from_toml(
        "[stamps]\ndestination_cost = 250\npr_cost = -3\nlr_stamp_timeout = 0.001",
    )
    .expect("parse");
    assert_eq!(policy.destination_cost, StampCost::MAX);
    assert_eq!(policy.pr_cost, StampCost::ZERO);
    assert_eq!(policy.lr_stamp_timeout, Duration::from_millis(20));
}

#[test]
fn non_finite_values_are_refused() {
    for input in ["[stamps]\npr_cost = nan", "[stamps]\nlr_stamp_timeout = inf"] {
        let error = StampPolicyConfig::from_toml(input).expect_err(input);
        assert!(error.to_string().contains("must be a finite number"), "{error}");
        assert!(DaemonConfig::from_toml(input).is_err(), "{input}");
    }
}

#[test]
fn unknown_keys_are_refused_so_a_typo_cannot_open_a_node() {
    let input = "[stamps]\nenforce_stamp = true";
    let error = DaemonConfig::from_toml(input).expect_err("typo refused");
    assert!(error.to_string().contains("enforce_stamp"), "{error}");
}

#[test]
fn unsupported_upstream_keys_are_accepted_and_reported() {
    let policy = StampPolicyConfig::from_toml(
        "[stamps]\nlr_cost = 12.5\nmax_workers = 2\nworker_niceness = 10\npr_stamp_timeout = 15",
    )
    .expect("parse");
    assert_eq!(policy.ignored, IGNORED_STAMP_KEYS.to_vec());
    let rest = StampPolicyConfig { ignored: Vec::new(), ..policy };
    assert_eq!(rest, StampPolicyConfig::default(), "nothing else changes");
}

#[test]
fn the_summary_names_both_directions() {
    let default = StampPolicyConfig::default().to_string();
    assert_eq!(
        default,
        "inbound enforcement off (announce 23.5, path request 15.8, link request destination \
         cost); outbound announces 25.0, path requests 15.8, link requests always (12.5 without \
         an announced cost) (15 s key search)"
    );
    let private = StampPolicyConfig::from_toml(
        "[stamps]\nenforce_stamps = true\nstamp_destinations = false\nstamp_prs = false\nstamp_lrs = false",
    )
    .expect("parse")
    .to_string();
    assert!(private.starts_with("inbound enforcement on"), "{private}");
    assert!(
        private.contains(
            "outbound announces unstamped, path requests unstamped, link requests unstamped"
        ),
        "{private}"
    );
}

#[test]
fn applying_the_policy_sets_generation_and_enforcement_independently() {
    let identity = rns_core::identity::PrivateIdentity::new_from_rand(rand_core::OsRng);
    let transport_identity =
        rns_transport::identity_bridge::to_transport_private_identity(&identity);
    let mut config = TransportConfig::new("stamp-policy", &transport_identity, true);
    let policy = StampPolicyConfig::from_toml(
        "[stamps]\nenforce_stamps = true\ndestination_cost = 10\npr_cost = 9",
    )
    .expect("parse");
    policy.apply_to_transport(&mut config, None);
    assert_eq!(
        config.announce_stamp_policy(),
        AnnounceStampPolicy { required: cost(10.0), enforced: true }
    );

    let mut lenient = TransportConfig::new("stamp-policy", &transport_identity, true);
    StampPolicyConfig::default().apply_to_transport(&mut lenient, None);
    assert_eq!(
        lenient.announce_stamp_policy(),
        AnnounceStampPolicy { required: StampCost::DESTINATION_COST, enforced: false }
    );
}

#[test]
fn per_interface_costs_stay_on_their_interface_and_leave_the_section_alone() {
    let config = DaemonConfig::from_toml(
        r#"
interfaces = [{ type = "tcp_client", name = "uplink", host = "127.0.0.1", port = 4242, destination_cost = 5.0, pr_cost = 1.0 }]
[stamps]
enforce_stamps = true
"#,
    )
    .expect("upstream per-interface keys do not stop the daemon");
    assert_eq!(config.stamps.destination_cost, StampCost::DESTINATION_COST);
    assert_eq!(config.stamps.pr_cost, StampCost::PATH_REQUEST_COST);
    let uplink = &config.interfaces[0];
    assert_eq!((uplink.destination_cost, uplink.pr_cost), (Some(5.0), Some(1.0)));
}

#[test]
fn documented_examples_parse_to_the_profiles_they_describe() {
    let parse = |input: &str| DaemonConfig::from_toml(input).expect("example parses").stamps;
    let public = parse(include_str!("../../../../../docs/examples/network-stamps/public.toml"));
    assert_eq!(public, StampPolicyConfig::default());

    let strict = parse(include_str!("../../../../../docs/examples/network-stamps/strict.toml"));
    assert_eq!(strict, StampPolicyConfig { enforce_stamps: true, ..StampPolicyConfig::default() });

    let private =
        parse(include_str!("../../../../../docs/examples/network-stamps/private-mesh.toml"));
    assert!(!private.enforce_stamps);
    assert!(!private.stamp_destinations && !private.stamp_prs && !private.stamp_lrs);
}

#[test]
fn oversized_lr_stamp_timeout_is_rejected_without_panicking() {
    assert!(StampPolicyConfig::from_toml("[stamps]\nlr_stamp_timeout = 1e30\n").is_err());
    assert!(StampPolicyConfig::from_toml("[stamps]\nlr_stamp_timeout = 1e18\n").is_err());
    let ok = StampPolicyConfig::from_toml("[stamps]\nlr_stamp_timeout = 3600.0\n").expect("valid");
    assert_eq!(ok.lr_stamp_timeout, Duration::from_secs(3600));
}
