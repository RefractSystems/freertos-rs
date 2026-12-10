#!/usr/bin/env bash
# Stage the 8 guest firmware ELFs required by freertos-rs-ci.yml into OUT_DIR (default: build).
set -euo pipefail

OUT_DIR="${1:-build}"
mkdir -p "${OUT_DIR}"

REQUIRED_ELFS=(
  "freertos_rs_nrf52840.elf"
  "freertos_rs_stack_guard.elf"
  "freertos_c_stack_guard.elf"
  "freertos_rs_esp32c6.elf"
  "sender.elf"
  "relay_rs.elf"
  "sink.elf"
  "sender_mv_rs.elf"
  "node_rx_mv_rs.elf"
)

if [ -f "MODULE.bazel" ] && [ -x "./docker/bazel_build_with_remote_cache.sh" ]; then
  ./docker/bazel_build_with_remote_cache.sh build \
    //examples/freertos-rs:freertos_rs_nrf52840_elf \
    //examples/freertos-rs:freertos_rs_stack_guard_elf \
    //examples/freertos-rs:freertos_c_stack_guard_elf \
    //examples/freertos-rs:freertos_rs_esp32c6_elf \
    //tests/fixtures/guest_apps/freertos_nrf52840_3node_relay:sender_elf \
    //tests/fixtures/guest_apps/freertos_nrf52840_3node_relay:relay_rs_elf \
    //tests/fixtures/guest_apps/freertos_nrf52840_3node_relay:sink_elf \
    //tests/fixtures/guest_apps/freertos_nrf52840_3node_relay:sender_mv_rs_elf \
    //tests/fixtures/guest_apps/freertos_esp32c6_802154:node_rx_mv_rs_elf
  cp -L bazel-bin/examples/freertos-rs/*.elf "${OUT_DIR}/"
  cp -L bazel-bin/tests/fixtures/guest_apps/freertos_nrf52840_3node_relay/{sender,relay_rs,sink,sender_mv_rs}.elf "${OUT_DIR}/"
  cp -L bazel-bin/tests/fixtures/guest_apps/freertos_esp32c6_802154/node_rx_mv_rs.elf "${OUT_DIR}/"
elif [ -d "demos" ]; then
  for elf in "${REQUIRED_ELFS[@]}"; do
    cp -L "demos/${elf}" "${OUT_DIR}/${elf}"
  done
elif [ -s "${OUT_DIR}/${REQUIRED_ELFS[0]}" ]; then
  : # Pre-staged by export.py --firmware-root; verified below.
else
  echo "ERROR: missing ${OUT_DIR}/${REQUIRED_ELFS[0]}; run inside virtmcu Bazel workspace or export with --firmware-root" >&2
  exit 1
fi

for elf in "${REQUIRED_ELFS[@]}"; do
  test -s "${OUT_DIR}/${elf}" || {
    echo "ERROR: missing staged ELF ${OUT_DIR}/${elf}" >&2
    exit 1
  }
done
