//! The Kalahari operator: `KalahariCluster`, `KalahariAddress`,
//! `KalahariUser`, `KalahariPermission` and `KalahariTenancyPolicy`
//! (`kalahari.softwarity.io/v1alpha1`).
//!
//! ```text
//! kalahari-operator          runs the controllers (in the cluster, or with
//!                            the current kubeconfig)
//! kalahari-operator crds     prints the CRDs (YAML)
//! ```

mod admin;
mod broker;
#[cfg(feature = "cluster")]
mod cluster;
mod controller;
mod crd;
mod error;
mod status;
mod tenancy;

use std::sync::Arc;
use std::time::Duration;

use kube::runtime::{Controller, watcher};
use kube::{Api, Client};

use controller::{Ctx, address, drain, permission, resync, retry, user};
use crd::{KalahariAddress, KalahariBroker, KalahariPermission, KalahariUser};

/// The broker's image when a `KalahariCluster` names none: the release
/// this operator is built with.
const DEFAULT_IMAGE: &str = concat!("docker.io/softwarity/kalahari:", env!("CARGO_PKG_VERSION"));

fn env_secs(name: &str, default: u64) -> Duration {
    Duration::from_secs(
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(default),
    )
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    match args.first().map(String::as_str) {
        Some("crds") => {
            // `--core`: without KalahariCluster; `--cluster`: it alone.
            #[allow(unused_mut)]
            let mut all = if flag("--cluster") {
                Vec::new()
            } else {
                crd::all()
            };
            #[cfg(feature = "cluster")]
            if !flag("--core") {
                all.push(<cluster::KalahariCluster as kube::CustomResourceExt>::crd());
            }
            if flag("--json") {
                println!("{}", serde_json::to_string_pretty(&all)?);
                return Ok(());
            }
            for c in all {
                println!("---");
                print!("{}", serde_norway::to_string(&c)?);
            }
            return Ok(());
        }
        Some("--version") => {
            println!("kalahari-operator {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("run") | None => {}
        Some(other) => anyhow::bail!(
            "unknown command {other}: kalahari-operator [run [--without-cluster] | crds [--core | --cluster] [--json] | --version]"
        ),
    }
    // KalahariCluster's controller, unless turned off (its CRD and rights
    // not installed).
    #[cfg(feature = "cluster")]
    let with_cluster = !flag("--without-cluster");
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,kube=warn")),
        )
        .init();
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let client = Client::try_default().await?;
    let ctx = Arc::new(Ctx {
        client: client.clone(),
        resync: env_secs("KALAHARI_RESYNC_SECONDS", 300),
        default_image: std::env::var("KALAHARI_DEFAULT_IMAGE")
            .unwrap_or_else(|_| DEFAULT_IMAGE.into()),
    });
    tracing::info!(version = env!("CARGO_PKG_VERSION"), image = %ctx.default_image, "kalahari-operator starting");
    // Every resource declared again on a broker's loss or a policy change.
    let (tx_a, rx_a) = futures::channel::mpsc::channel::<()>(1);
    let (tx_u, rx_u) = futures::channel::mpsc::channel::<()>(1);
    let (tx_p, rx_p) = futures::channel::mpsc::channel::<()>(1);
    tokio::spawn(resync::run(ctx.clone(), vec![tx_a, tx_u, tx_p]));
    let cfg = watcher::Config::default();
    let brokers = Controller::new(Api::<KalahariBroker>::all(client.clone()), cfg.clone())
        .shutdown_on_signal()
        .run(controller::broker::reconcile, retry, ctx.clone());
    #[cfg(feature = "cluster")]
    let clusters = {
        let (client, cfg, ctx) = (client.clone(), cfg.clone(), ctx.clone());
        async move {
            if !with_cluster {
                return;
            }
            let c = Controller::new(
                Api::<cluster::KalahariCluster>::all(client.clone()),
                cfg.clone(),
            )
            .owns(
                Api::<k8s_openapi::api::apps::v1::StatefulSet>::all(client.clone()),
                cfg.clone(),
            )
            .shutdown_on_signal()
            .run(cluster::controller::reconcile, retry, ctx.clone());
            drain(c, "KalahariCluster").await
        }
    };
    #[cfg(not(feature = "cluster"))]
    let clusters = async {};
    let addresses = Controller::new(Api::<KalahariAddress>::all(client.clone()), cfg.clone())
        .reconcile_all_on(rx_a)
        .shutdown_on_signal()
        .run(address::reconcile, retry, ctx.clone());
    let users = Controller::new(Api::<KalahariUser>::all(client.clone()), cfg.clone())
        .reconcile_all_on(rx_u)
        .shutdown_on_signal()
        .run(user::reconcile, retry, ctx.clone());
    let permissions = Controller::new(Api::<KalahariPermission>::all(client.clone()), cfg.clone())
        .reconcile_all_on(rx_p)
        .shutdown_on_signal()
        .run(permission::reconcile, retry, ctx.clone());
    tokio::join!(
        clusters,
        drain(brokers, "KalahariBroker"),
        drain(addresses, "KalahariAddress"),
        drain(users, "KalahariUser"),
        drain(permissions, "KalahariPermission"),
    );
    Ok(())
}
