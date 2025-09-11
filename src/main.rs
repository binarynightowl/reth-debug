//! A simple reth node that can be used for testing.

use std::sync::Arc;
use alloy::primitives::{Address, B256};
use alloy::primitives::utils::format_ether;
use alloy::providers::Provider;
use alloy::rpc::types::engine::PayloadAttributes;
use alloy::signers::local::{MnemonicBuilder, coins_bip39::English};
use clap::Parser;
use reth_e2e_test_utils::node::NodeTestContext;
use reth_e2e_test_utils::testsuite::TestBuilder;
use reth_e2e_test_utils::testsuite::actions::ProduceBlocks;
use reth_e2e_test_utils::testsuite::setup::{NetworkSetup, Setup};
use reth_ethereum::chainspec::{ChainSpecBuilder, MAINNET};
use reth_ethereum::node::builder::NodeHandle;
use reth_ethereum::node::{EthEngineTypes, EthereumNode};
use reth_ethereum::tasks::TaskManager;
use reth_ethereum_cli::{Cli, chainspec::EthereumChainSpecParser};
use reth_ethereum_engine_primitives::EthPayloadBuilderAttributes;
use reth_tracing::tracing::info;
use reth_transaction_pool::TransactionPool;
use reth_cli::chainspec::parse_genesis;

async fn setup_test_boilerplate() -> eyre::Result<(TaskManager, Arc<EthereumChainSpec>)> {
    let tasks = TaskManager::current();

    let genesis_path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/eth-genesis.json");
    let genesis_json = std::fs::read_to_string(genesis_path).expect("Failed to read genesis file");
    let genesis = parse_genesis(&genesis_json).expect("Failed to parse genesis");
    let chain_spec = Arc::new(EthereumChainSpecParser::from(genesis));

    Ok((tasks, chain_spec))
}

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


fn main() {
    // let setup = Setup::default()
    //     .with_chain_spec(Arc::new(
    //         ChainSpecBuilder::default()
    //             .chain(MAINNET.chain)
    //             .genesis(serde_json::from_str(include_str!("genesis.json")).unwrap())
    //             .cancun_activated()
    //             .build(),
    //     ))
    //     .with_network(NetworkSetup::single_node());
    //
    // let test = TestBuilder::new()
    //     .with_setup(setup)
    //     .with_action(ProduceBlocks::<EthEngineTypes>::new(5))
    //     .with_action(ProduceBlocks::<EthEngineTypes>::new(2));
    //
    // test.run::<EthereumNode>().await?;
    //
    // Ok(())

    let args = vec!["reth-debug", "node", "--dev", "--dev.block-time", "1sec"];

    Cli::<EthereumChainSpecParser>::parse_from(args)
        .run(|builder, _args| async move {
            let NodeHandle {
                node,
                node_exit_future,
            } = builder
                .node(EthereumNode::default())
                .launch_with_debug_capabilities()
                .await?;

            let data_dir = node.data_dir.data_dir().to_path_buf();
            info!("Node data directory: {:?}", data_dir);

            let pool = node.pool.clone();
            node.task_executor.spawn(Box::pin(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(10));
                loop {
                    interval.tick().await;
                    let pool_size = pool.pool_size();
                    info!("Current pool size: {:?}", pool_size);
                }
            }));

            let rpc_handle = node.rpc_server_handle().clone();
            node.task_executor.spawn(Box::pin(async move {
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
                            rpc_handle.eth_http_provider_with_wallet(wallet).unwrap(),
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
                for (i, (recipient_addr, _, _)) in test_accounts.iter().enumerate().skip(1) {
                    // Create and send transaction
                    let tx = alloy::rpc::types::TransactionRequest::default()
                        .from(*sender_addr)
                        .to(*recipient_addr)
                        .value(alloy::primitives::utils::parse_ether("1").unwrap()); // 1 ETH

                    let pending_tx = sender_provider.send_transaction(tx).await.unwrap();
                    let receipt = pending_tx.get_receipt().await.unwrap();

                    info!(
                        "Sent 1 ETH to account {} ({:?}) - tx: {:?}",
                        i, recipient_addr, receipt.transaction_hash
                    );
                }
            }));

            let mut ctx = NodeTestContext::new(node, eth_payload_attributes).await?;


            node_exit_future.await
        })
        .unwrap();

}
