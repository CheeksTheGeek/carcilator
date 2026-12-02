# USB4 checker mutation report

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

`tools/usb4/mutate.sh` on the final tree: 8 hooked limits shifted by +1 and -1 and all 88 rules switched off one at a time.
Result: 104 mutants, 104 killed, 0 survived, 0 not reached. Unexplained survivors: 0.

## Limit mutants

| mutant | killed by |
|---|---|
| `C_fwd:+1` | boundary:response_time_is_tcpresponse_plus_tcpforward_per_link |
| `C_fwd:-1` | boundary:response_time_is_tcpresponse_plus_tcpforward_per_link |
| `C_resp:+1` | boundary:response_time_is_tcpresponse_plus_tcpforward_per_link |
| `C_resp:-1` | boundary:response_time_is_tcpresponse_plus_tcpforward_per_link |
| `F_credits:+1` | boundary:credit_grant_interval_is_200_us |
| `F_credits:-1` | boundary:credit_grant_interval_is_200_us |
| `F_sync:+1` | boundary:credit_sync_interval_is_64_ms |
| `F_sync:-1` | boundary:credit_sync_interval_is_64_ms |
| `N_skew:+1` | boundary:hot_plug_retransmission_window_is_the_timeout_within_skew_and_slack |
| `N_skew:-1` | boundary:hot_plug_retransmission_window_is_the_timeout_within_skew_and_slack |
| `N_slack:+1` | boundary:an_unacknowledged_event_is_expected_again_within_the_timeout_plus_slack_plus_skew |
| `N_slack:-1` | boundary:an_unacknowledged_event_is_expected_again_within_the_timeout_plus_slack_plus_skew |
| `N_timeout:+1` | boundary:an_unacknowledged_event_is_expected_again_within_the_timeout_plus_slack_plus_skew |
| `N_timeout:-1` | boundary:an_unacknowledged_event_is_expected_again_within_the_timeout_plus_slack_plus_skew |
| `O_bound:+1` | boundary:a_router_operation_may_take_100_ms |
| `O_bound:-1` | boundary:a_router_operation_may_take_100_ms |

## Rule mutants

All 88 `off:<rule>` mutants are killed by `negatives` (the exhaustive negative test of the rule) or an earlier suite.
