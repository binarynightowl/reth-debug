//! A simple reth node that can be used for testing.

use alloy::primitives::utils::format_ether;
use alloy::primitives::{Address, B256};
use alloy::providers::Provider;
use alloy::rpc::types::engine::PayloadAttributes;
use alloy::signers::local::{MnemonicBuilder, coins_bip39::English};
use reth_db::test_utils::TempDatabase;
use reth_e2e_test_utils::node::NodeTestContext;
use reth_ethereum::chainspec::{ChainSpecBuilder, MAINNET};
use reth_ethereum::node::EthereumNode;
use reth_ethereum::node::builder::{NodeBuilder, NodeHandle};
use reth_ethereum::tasks::TaskManager;
use reth_ethereum_engine_primitives::EthPayloadBuilderAttributes;
use reth_node_core::args::RpcServerArgs;
use reth_node_core::node_config::NodeConfig;
use reth_tracing::tracing::info;
use reth_transaction_pool::TransactionPool;
use std::sync::Arc;
use reth_tracing::tracing_subscriber;
use tracing_subscriber::{fmt, EnvFilter};
use std::fs;
use tokio::io::AsyncWriteExt;

fn eth_payload_attributes(timestamp: u64) -> EthPayloadBuilderAttributes {
    let attributes = PayloadAttributes {
        timestamp,
        prev_randao: B256::ZERO,
        suggested_fee_recipient: Address::ZERO,
        withdrawals: Some(vec![]),
        parent_beacon_block_root: Some(B256::ZERO),
    };
    EthPayloadBuilderAttributes::new(B256::ZERO, attributes)
}

#[tokio::main]
async fn main() -> eyre::Result<()> {
    // Initialize tracing
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env().add_directive("info".parse()?))
        .init();
    
    info!("Starting reth debug node...");
    
    let chain_spec = Arc::new(
        ChainSpecBuilder::default()
            .chain(MAINNET.chain)
            .genesis(serde_json::from_str(include_str!("genesis.json"))?)
            .cancun_activated()
            .prague_activated()
            .build(),
    );

    let node_config = NodeConfig::new(chain_spec.clone())
        .with_unused_ports()
        .with_rpc(RpcServerArgs::default().with_unused_ports().with_http());

    let tasks = TaskManager::current();

    // Use NodeBuilder::testing_node to create a node with temporary database
    let NodeHandle {
        node,
        node_exit_future,
    } = NodeBuilder::new(node_config)
        .testing_node(tasks.executor())
        .node(EthereumNode::default())
        .launch()
        .await?;

    info!("Node data directory: {:?}", node.data_dir.data_dir());

    let pool = node.pool.clone();
    let rpc_handle = node.rpc_server_handle().clone();
    node.task_executor.spawn(Box::pin(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(10));
        loop {
            interval.tick().await;
            let pool_size = pool.pool_size();
            info!("Current pool size: {:?}", pool_size);
        }
    }));

    let mut ctx = NodeTestContext::new(node, eth_payload_attributes).await?;

    // Generate the test accounts from the standard dev mnemonic
    let mnemonic = "test test test test test test test test test test test junk";
    let test_accounts = (0..20)
        .map(|idx| {
            let wallet = MnemonicBuilder::<English>::default()
                .phrase(mnemonic)
                .index(idx)
                .unwrap()
                .build()
                .unwrap();
            (
                wallet.address(),
                wallet.clone(),
                rpc_handle
                    .eth_http_provider_with_wallet(wallet)
                    .expect("Failed to create HTTP provider with wallet"),
            )
        })
        .collect::<Vec<_>>();

    let http_provider = rpc_handle.eth_http_provider().unwrap();

    // Check initial balances
    info!("Initial balances of test accounts:");
    for (i, (addr, _, _)) in test_accounts.iter().enumerate() {
        let balance = http_provider.get_balance(*addr).await.unwrap();
        info!(
            "  Account {} ({:?}): {} ETH",
            i,
            addr,
            format_ether(balance)
        );
    }

    let (sender_addr, _, sender_provider) = &test_accounts[0];
    for (_i, (recipient_addr, _, _)) in test_accounts.iter().enumerate().skip(1) {
        // Create and send transaction
        let tx = alloy::rpc::types::TransactionRequest::default()
            .from(*sender_addr)
            .to(*recipient_addr)
            .value(alloy::primitives::utils::parse_ether("1").unwrap()); // 1 ETH

        let _pending_tx = sender_provider.send_transaction(tx).await.unwrap();
    }

    info!("Waiting 3 seconds...");
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;

    ctx.advance_block().await?;

    Ok(())
}
