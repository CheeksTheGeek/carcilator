# USB4 checker mutation report

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

`tools/usb4/mutate.sh` on the final tree: 20 hooked limits shifted by +1 and -1 and all 119 rules switched off one at a time, every test binary under
`prlimit --as=8589934592 -- timeout 900` (the un-mutated binaries pass under the same wrapper first; a kill by the cap or the timeout counts as killed).
Result: 159 mutants, 159 killed, 0 survived, 0 not reached. Unexplained survivors: 0.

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
| `G_notify:+1` | boundary:dp_bw_and_pcie_wake_notifications_are_due_within_tcpresponse_plus_the_observation_skew |
| `G_notify:-1` | boundary:dp_bw_and_pcie_wake_notifications_are_due_within_tcpresponse_plus_the_observation_skew |
| `I_hirst:+1` | boundary:host_interface_reset_bit_clears_within_10_ms |
| `I_hirst:-1` | boundary:host_interface_reset_bit_clears_within_10_ms |
| `I_hrr:+1` | boundary:host_router_reset_bit_clears_within_500_ms |
| `I_hrr:-1` | boundary:host_router_reset_bit_clears_within_500_ms |
| `I_irq:+1` | boundary:an_unmasked_pending_cause_is_served_within_10_us |
| `I_irq:-1` | boundary:an_unmasked_pending_cause_is_served_within_10_us |
| `I_itr:+1` | boundary:interrupts_of_a_vector_are_interval_times_256_ns_apart |
| `I_itr:-1` | boundary:interrupts_of_a_vector_are_interval_times_256_ns_apart |
| `I_vac:+1` | boundary:the_vacancy_status_is_judged_against_indexes_read_within_5_us |
| `I_vac:-1` | boundary:the_vacancy_status_is_judged_against_indexes_read_within_5_us |
| `N_skew:+1` | boundary:hot_plug_retransmission_window_is_the_timeout_within_skew_and_slack |
| `N_skew:-1` | boundary:hot_plug_retransmission_window_is_the_timeout_within_skew_and_slack |
| `N_slack:+1` | boundary:an_unacknowledged_event_is_expected_again_within_the_timeout_plus_slack_plus_skew |
| `N_slack:-1` | boundary:an_unacknowledged_event_is_expected_again_within_the_timeout_plus_slack_plus_skew |
| `N_timeout:+1` | boundary:an_unacknowledged_event_is_expected_again_within_the_timeout_plus_slack_plus_skew |
| `N_timeout:-1` | boundary:an_unacknowledged_event_is_expected_again_within_the_timeout_plus_slack_plus_skew |
| `N_wake:+1` | boundary:dp_bw_and_pcie_wake_notifications_are_due_within_tcpresponse_plus_the_observation_skew |
| `N_wake:-1` | boundary:dp_bw_and_pcie_wake_notifications_are_due_within_tcpresponse_plus_the_observation_skew |
| `O_bound:+1` | boundary:a_router_operation_may_take_100_ms |
| `O_bound:-1` | boundary:a_router_operation_may_take_100_ms |
| `T_post_late:+1` | boundary:time_posting_is_late_2_s_after_the_host_router_time_reached_the_post_time |
| `T_post_late:-1` | boundary:time_posting_is_late_2_s_after_the_host_router_time_reached_the_post_time |
| `T_postv:+1` | boundary:local_time_after_time_posting_is_within_100_ms_of_the_post_local_time_plus_the_time_since |
| `T_postv:-1` | boundary:local_time_after_time_posting_is_within_100_ms_of_the_post_local_time_plus_the_time_since |
| `U_hca:+1` | boundary:host_controller_ack_is_due_within_tsethca_plus_the_observation_skew |
| `U_hca:-1` | boundary:host_controller_ack_is_due_within_tsethca_plus_the_observation_skew |
| `U_itp:+1` | boundary:itp_packets_are_125_us_plus_or_minus_1_us_apart |
| `U_itp:-1` | boundary:itp_packets_are_125_us_plus_or_minus_1_us_apart |
| `U_itp_tol:+1` | boundary:itp_packets_are_125_us_plus_or_minus_1_us_apart |
| `U_itp_tol:-1` | boundary:itp_packets_are_125_us_plus_or_minus_1_us_apart |

## Rule mutants

All 119 of 119 `off:<rule>` mutants are killed (`boundary`, `negatives`): the exhaustive negative test of a rule fails when the checker drops its report.
