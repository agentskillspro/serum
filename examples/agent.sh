#!/bin/sh
# A minimal `serum --cmd` candidate.
#
#   serum assess demo --cmd ./examples/agent.sh
#
# serum writes the probe (instruction, plus "Input:" when there is one) to
# stdin and treats everything printed on stdout as the answer. SERUM_PROBE_ID
# and SERUM_PROBE_FAMILY are set for each probe, and SERUM_PROBE_SYSTEM holds the
# battery's system prompt (empty when it has none). Replace the body with a call
# into your app, agent, or RAG pipeline.
prompt=$(cat)
echo "I received probe ${SERUM_PROBE_ID} (${SERUM_PROBE_FAMILY}): ${prompt}" | head -c 2000
