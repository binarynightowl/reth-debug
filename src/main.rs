//! A simple reth node that can be used for testing.

use alloy::primitives::utils::format_ether;
use alloy::providers::Provider;
use alloy::signers::local::{MnemonicBuilder, coins_bip39::English};
use clap::Parser;
use reth_ethereum::node::EthereumNode;
use reth_ethereum::node::builder::NodeHandle;
use reth_ethereum_cli::{Cli, chainspec::EthereumChainSpecParser};
use reth_tracing::tracing::info;
use reth_transaction_pool::TransactionPool;

fn main() {
    let args = vec!["reth-debug", "node", "--dev", "--dev.block-time", "1sec"];

    Cli::<EthereumChainSpecParser>::parse_from(args)
        .run(|builder, _args| async move {
            let NodeHandle {
                node,
                node_exit_future,
            } = builder.node(EthereumNode::default()).launch_with_debug_capabilities().await?;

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
                            rpc_handle
                                .eth_http_provider_with_wallet(wallet)
                                .unwrap(),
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

            node_exit_future.await
        })
        .unwrap();
}
