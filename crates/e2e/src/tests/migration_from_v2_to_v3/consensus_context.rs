//! Tests that consensus context appears only after the T3 fork activates.

use std::time::Duration;

use alloy::consensus::BlockHeader as _;
use commonware_macros::test_traced;
use commonware_runtime::{
    Clock as _, Metrics as _, Runner as _,
    deterministic::{self, Runner},
};
use futures::future::join_all;
use reth_ethereum::provider::BlockReader as _;

use crate::{CONSENSUS_NODE_PREFIX, Setup, setup_validators};

#[test_traced]
fn context_appears_after_t3_activation() {
    let _ = tempo_eyre::install();

    // T2 active at genesis, T3 activates at timestamp 5.
    let t3_time = 5;

    let setup = Setup::new()
        .how_many_signers(4)
        .epoch_length(100)
        .t2_time(0)
        .t3_time(t3_time)
        .seed(0);

    let cfg = deterministic::Config::default().with_seed(setup.seed);
    let executor = Runner::from(cfg);

    executor.start(|mut context| async move {
        // HACK: Sleep 1 second to ensure the deterministic runtime returns
        // .current().epoch_millis() > 1000.
        context.sleep(Duration::from_secs(1)).await;

        let (mut nodes, _execution_runtime) = setup_validators(&mut context, setup).await;

        join_all(nodes.iter_mut().map(|node| node.start(&context))).await;

        let uid = nodes[0].uid();
        let provider = nodes[0].execution_provider();

        'setup: loop {
            for line in context.encode().lines() {
                if !line.starts_with(CONSENSUS_NODE_PREFIX) {
                    continue;
                }

                let mut parts = line.split_whitespace();
                let metric = parts.next().unwrap();
                let value = parts.next().unwrap();
                if metric.contains(uid) && metric.ends_with("_marshal_processed_height") {
                    let height = value.parse::<u64>().unwrap();
                    if height >= 10 {
                        break 'setup;
                    }
                }
            }

            context.sleep(Duration::from_secs(1)).await;
        }

        // Genesis block should not have a consensus context (T3 not active at genesis).
        let genesis = provider.block_by_number(0).ok().flatten().unwrap();
        assert!(
            genesis.header.consensus_context.is_none(),
            "genesis block must not have a consensus context before T3"
        );

        let mut activated_height: u64 = 0;

        // Walk produced blocks and verify the context boundary.
        for height in 1..=10 {
            let block = provider.block_by_number(height).ok().flatten().unwrap();
            if block.header.timestamp() < t3_time {
                assert!(block.header.consensus_context.is_none());
            } else {
                if activated_height == 0 {
                    activated_height = block.header.number();
                }

                assert!(block.header.consensus_context.is_some());
            }
        }

        assert!(activated_height > 0);
    });
}
