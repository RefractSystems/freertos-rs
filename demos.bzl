"""Parameterized Bazel macros for freertos-rs pure-Rust demos and C-vs-Rust parity ELFs."""

load(":embedded.bzl", "embedded_staticlib")

_ARM_CFLAGS = "--target=arm-none-eabi -mcpu=cortex-m4 -mthumb -mfloat-abi=softfp -mfpu=fpv4-sp-d16"
_ARM_LD = "-nostdlib -fuse-ld=lld -Ttests/fixtures/guest_apps/freertos_nrf52840/harness/linker.ld -Wl,--gc-sections"
_RV32_CFLAGS = "--target=riscv32-none-elf -march=rv32imac -mabi=ilp32"
_RV32_LD = "-nostdlib -fuse-ld=lld -Ttests/fixtures/guest_apps/esp32c6_freertos_demo/harness/linker.ld -Wl,--gc-sections"
_COMMON_C_FLAGS = "-Os -g -ffreestanding -ffunction-sections -fdata-sections -nostdlib"

def _pure_rs_demo(name):
    src = "examples/{}.rs".format(name)
    for suffix, rlib, plat in [
        ("thumbv7em", ":freertos_rs_thumbv7em_rlib", ":nrf52840_platform"),
        ("riscv32", ":freertos_rs_riscv32_rlib", ":esp32c6_platform"),
    ]:
        embedded_staticlib(
            name = "{}_pure_rs_{}".format(name, suffix),
            crate_name = name,
            externs = {rlib: "freertos_rs"},
            out_name = "lib{}_{}.a".format(name, suffix),
            root_src = src,
            srcs = [src],
            target_platform = plat,
        )

def _c_kernel_archive(
        name,
        arch,
        extra_c = None,
        extra_srcs = None,
        shim_c = None,
        config_sed = None):
    if arch == "arm":
        cflags = _ARM_CFLAGS + " " + _COMMON_C_FLAGS
        hdir = "tests/fixtures/guest_apps/freertos_nrf52840/harness"
        port_cmds = """
            clang $$CFLAGS -c "$$KSRC/portable/GCC/ARM_CM4F/port.c" -o "$$TMPD/port.o"
        """
        inc_extra = "-I$$KSRC/portable/GCC/ARM_CM4F"
        base_srcs = ["//tests/fixtures/guest_apps/freertos_nrf52840:fixtures"]
    else:
        cflags = _RV32_CFLAGS + " " + _COMMON_C_FLAGS
        hdir = "tests/fixtures/guest_apps/esp32c6_freertos_demo/harness"
        port_def = "-DvPortSysTickHandler=vPortSysTickHandler_unused " if any(["esp32c6_systimer" in s for s in (shim_c or [])]) else ""
        port_cmds = """
            clang $$CFLAGS """ + port_def + """-c "$$HDIR/port.c" -o "$$TMPD/port.o"
            clang $$CFLAGS -c "$$HDIR/portasm.S" -o "$$TMPD/portasm.o"
        """
        inc_extra = ""
        base_srcs = [
            "//tests/fixtures/guest_apps/esp32c6_freertos_demo:fixtures",
            "//tests/fixtures/guest_apps/freertos_nrf52840:fixtures",
        ]

    cfg_cmd = config_sed + ' > "$$TMPD/FreeRTOSConfig.h"' if config_sed else 'cp "$$HDIR/FreeRTOSConfig.h" "$$TMPD/FreeRTOSConfig.h"'
    extra_compile = ""
    if extra_c:
        extra_compile += 'clang $$CFLAGS -c "$(location ' + extra_c + ')" -o "$$TMPD/extra.o"\n        '
    if shim_c:
        for idx, sc in enumerate(shim_c):
            c_def = "-DFREERTOS_C_ORACLE " if "esp32c6_systimer" in sc else ""
            extra_compile += 'clang $$CFLAGS ' + c_def + '-c examples/freertos-rs/' + sc + ' -o "$$TMPD/shim_' + str(idx) + '.o"\n        '

    native.genrule(
        name = name,
        srcs = base_srcs + (extra_srcs or []),
        outs = ["lib{}.a".format(name)],
        cmd = """
            set -euo pipefail
            KSRC="tests/fixtures/guest_apps/freertos_nrf52840/vendor/FreeRTOS-Kernel"
            HDIR=\"""" + hdir + """\"
            TMPD=$$(mktemp -d)
            trap 'rm -rf "$$TMPD"' EXIT
            """ + cfg_cmd + """
            CFLAGS=\"""" + cflags + """ -I$$TMPD -I$$HDIR -I$$KSRC/include """ + inc_extra + """\"
            """ + port_cmds + """
            clang $$CFLAGS -c "$$KSRC/tasks.c" -o "$$TMPD/tasks.o"
            clang $$CFLAGS -c "$$KSRC/list.c" -o "$$TMPD/list.o"
            clang $$CFLAGS -c "$$KSRC/queue.c" -o "$$TMPD/queue.o"
            clang $$CFLAGS -c "$$KSRC/portable/MemMang/heap_4.c" -o "$$TMPD/heap_4.o"
            """ + extra_compile + """
            llvm-ar rcs $@ "$$TMPD"/*.o
        """,
    )

def _guest_obj(name, arch, src, headers):
    cflags = (_ARM_CFLAGS if arch == "arm" else _RV32_CFLAGS) + " " + _COMMON_C_FLAGS
    native.genrule(
        name = name,
        srcs = headers + [src],
        outs = ["{}.o".format(name[:-2])],
        cmd = """
            set -euo pipefail
            clang """ + cflags + """ -Iexamples/freertos-rs/include -c examples/freertos-rs/""" + src + """ -o $@
        """,
    )

def _parity_elfs(prefix, arch, guest_o, c_lib, extra_rs_deps = None, c_extra_deps = None):
    is_arm = arch == "arm"
    cc_flags = (_ARM_CFLAGS + " " + _ARM_LD) if is_arm else (_RV32_CFLAGS + " " + _RV32_LD)
    board_o = ":queue_demo_nrf52840_board.o" if is_arm else ":queue_demo_esp32c6_board.o"
    stubs_o = ":queue_demo_nrf52840_stubs.o" if is_arm else ":queue_demo_esp32c6_stubs.o"
    board_fix = "//tests/fixtures/guest_apps/freertos_nrf52840:fixtures" if is_arm else "//tests/fixtures/guest_apps/esp32c6_freertos_demo:fixtures"
    rs_lib = ":freertos_rs_thumbv7em" if is_arm else ":freertos_rs_riscv32"
    pure_lib = ":{}_demo_pure_rs_{}".format(prefix, "thumbv7em" if is_arm else "riscv32")
    extra_rs = extra_rs_deps or []
    c_extra = c_extra_deps or []

    for variant, deps, objs, klib in [
        ("c", [guest_o] + c_extra, [guest_o] + c_extra, c_lib),
        ("rs", [guest_o] + extra_rs, [guest_o] + extra_rs, rs_lib),
        ("pure_rs", extra_rs, extra_rs, pure_lib),
    ]:
        obj_locs = " ".join(["$(location {})".format(o) for o in [board_o, stubs_o] + objs + [klib]])
        native.genrule(
            name = "freertos_rs_{}_{}_{}_elf".format(prefix, "nrf52840" if is_arm else "esp32c6", variant),
            srcs = [board_o, stubs_o, board_fix, klib] + deps,
            outs = ["freertos_rs_{}_{}_{}.elf".format(prefix, "nrf52840" if is_arm else "esp32c6", variant)],
            cmd = """
                set -euo pipefail
                clang """ + cc_flags + """ """ + obj_locs + """ -o $@
            """,
        )

def freertos_rs_pure_rs_demos():
    """Declares pure-Rust no_std staticlib targets for all parity demos."""
    for name in [
        "queue_demo",
        "sync_demo",
        "timer_demo",
        "event_groups_demo",
        "notify_demo",
        "heap_demo",
        "task_demo",
    ]:
        _pure_rs_demo(name)

def freertos_rs_parity_elfs():
    """Declares C-oracle archives, guest objects, and parity ELFs for nRF52840 and ESP32-C6."""
    native.genrule(
        name = "prio_inherit_guest_objs",
        srcs = [
            "//tests/fixtures/guest_apps/freertos_nrf52840:fixtures",
            "include/FreeRTOS.h",
            "include/queue.h",
            "include/semphr.h",
            "include/task.h",
            "tests/prio_inherit_guest.c",
        ],
        outs = ["prio_inherit_guest.o", "prio_inherit_stubs.o"],
        cmd = """
            set -euo pipefail
            CFLAGS=\"""" + _ARM_CFLAGS + " " + _COMMON_C_FLAGS + """ -Iexamples/freertos-rs/include -Itests/fixtures/guest_apps/freertos_nrf52840/harness\"
            clang $$CFLAGS -c examples/freertos-rs/tests/prio_inherit_guest.c -o $(location prio_inherit_guest.o)
            clang $$CFLAGS -c tests/fixtures/guest_apps/freertos_nrf52840/harness/harness_stubs.c -o $(location prio_inherit_stubs.o)
        """,
    )
    for variant, klib in [
        ("rs", ":freertos_rs_thumbv7em"),
        ("c", "//tests/fixtures/guest_apps/freertos_nrf52840_3node_relay:freertos_c_a"),
    ]:
        native.genrule(
            name = "freertos_rs_prio_inherit_{}_elf".format(variant),
            srcs = [":prio_inherit_guest_objs", "//tests/fixtures/guest_apps/freertos_nrf52840:fixtures", klib],
            outs = ["freertos_rs_prio_inherit_{}.elf".format(variant)],
            cmd = """
                set -euo pipefail
                clang """ + _ARM_CFLAGS + " " + _ARM_LD + """ $(locations :prio_inherit_guest_objs) $(location """ + klib + """) -o $@
            """,
        )

    _c_kernel_archive("freertos_c_riscv32_a", "rv32")

    native.genrule(
        name = "queue_demo_nrf52840_objs",
        srcs = [
            "//tests/fixtures/guest_apps/freertos_nrf52840:fixtures",
            "include/FreeRTOS.h",
            "include/queue.h",
            "include/semphr.h",
            "include/task.h",
            "tests/board_uart.c",
            "tests/queue_demo_guest.c",
        ],
        outs = ["queue_demo_nrf52840_board.o", "queue_demo_nrf52840_guest.o", "queue_demo_nrf52840_stubs.o"],
        cmd = """
            set -euo pipefail
            CFLAGS=\"""" + _ARM_CFLAGS + " " + _COMMON_C_FLAGS + """ -Iexamples/freertos-rs/include -Itests/fixtures/guest_apps/freertos_nrf52840/harness\"
            clang $$CFLAGS -c examples/freertos-rs/tests/board_uart.c -o $(location queue_demo_nrf52840_board.o)
            clang $$CFLAGS -c examples/freertos-rs/tests/queue_demo_guest.c -o $(location queue_demo_nrf52840_guest.o)
            clang $$CFLAGS -c tests/fixtures/guest_apps/freertos_nrf52840/harness/harness_stubs.c -o $(location queue_demo_nrf52840_stubs.o)
        """,
    )
    _parity_elfs("queue", "arm", ":queue_demo_nrf52840_guest.o", "//tests/fixtures/guest_apps/freertos_nrf52840_3node_relay:freertos_c_a")

    native.genrule(
        name = "queue_demo_esp32c6_objs",
        srcs = [
            "//tests/fixtures/guest_apps/esp32c6_freertos_demo:fixtures",
            "include/FreeRTOS.h",
            "include/queue.h",
            "include/semphr.h",
            "include/task.h",
            "tests/board_uart.c",
            "tests/queue_demo_guest.c",
        ],
        outs = ["queue_demo_esp32c6_board.o", "queue_demo_esp32c6_guest.o", "queue_demo_esp32c6_stubs.o"],
        cmd = """
            set -euo pipefail
            CFLAGS=\"""" + _RV32_CFLAGS + " " + _COMMON_C_FLAGS + """ -Iexamples/freertos-rs/include -Itests/fixtures/guest_apps/esp32c6_freertos_demo/harness\"
            clang $$CFLAGS -c examples/freertos-rs/tests/board_uart.c -o $(location queue_demo_esp32c6_board.o)
            clang $$CFLAGS -c examples/freertos-rs/tests/queue_demo_guest.c -o $(location queue_demo_esp32c6_guest.o)
            clang $$CFLAGS -c tests/fixtures/guest_apps/esp32c6_freertos_demo/harness/harness_stubs.c -o $(location queue_demo_esp32c6_stubs.o)
        """,
    )
    _parity_elfs("queue", "rv32", ":queue_demo_esp32c6_guest.o", ":freertos_c_riscv32_a")

    for prefix, hdrs in [
        ("sync", ["include/FreeRTOS.h", "include/queue.h", "include/semphr.h", "include/task.h"]),
        ("timer", ["include/FreeRTOS.h", "include/task.h", "include/timers.h"]),
        ("event_groups", ["include/FreeRTOS.h", "include/event_groups.h", "include/task.h"]),
        ("notify", ["include/FreeRTOS.h", "include/task.h"]),
        ("heap", ["include/FreeRTOS.h", "include/task.h"]),
        ("task", ["include/FreeRTOS.h", "include/task.h"]),
    ]:
        _guest_obj("{}_demo_nrf52840_guest_o".format(prefix), "arm", "tests/{}_demo_guest.c".format(prefix), hdrs)
        _guest_obj("{}_demo_esp32c6_guest_o".format(prefix), "rv32", "tests/{}_demo_guest.c".format(prefix), hdrs)

    _parity_elfs("sync", "arm", ":sync_demo_nrf52840_guest_o", "//tests/fixtures/guest_apps/freertos_nrf52840_3node_relay:freertos_c_a")
    _parity_elfs("sync", "rv32", ":sync_demo_esp32c6_guest_o", ":freertos_c_riscv32_a")

    native.genrule(
        name = "freertos_kernel_timers_c",
        srcs = ["@freertos_kernel_v11_1_0//file"],
        outs = ["freertos_kernel_timers.c"],
        cmd = "set -euo pipefail; tar -xzOf $(location @freertos_kernel_v11_1_0//file) --wildcards '*/timers.c' > $@",
    )
    _c_kernel_archive(
        "freertos_c_timers_nrf52840_a",
        "arm",
        extra_c = ":freertos_kernel_timers_c",
        extra_srcs = [":freertos_kernel_timers_c", "tests/timers_oracle_shim.c"],
        shim_c = ["tests/timers_oracle_shim.c"],
        config_sed = "sed 's/#define configUSE_TIMERS 0/#define configUSE_TIMERS 1\\n#define configTIMER_TASK_PRIORITY 2\\n#define configTIMER_QUEUE_LENGTH 8\\n#define configTIMER_TASK_STACK_DEPTH 256/' \"$$HDIR/FreeRTOSConfig.h\"",
    )
    _c_kernel_archive(
        "freertos_c_timers_riscv32_a",
        "rv32",
        extra_c = ":freertos_kernel_timers_c",
        extra_srcs = [":freertos_kernel_timers_c", "tests/esp32c6_systimer.c", "tests/timers_oracle_shim.c"],
        shim_c = ["tests/esp32c6_systimer.c", "tests/timers_oracle_shim.c"],
        config_sed = "sed 's/#define configUSE_TIMERS 0/#define configUSE_TIMERS 1\\n#define configTIMER_TASK_PRIORITY 2\\n#define configTIMER_QUEUE_LENGTH 8\\n#define configTIMER_TASK_STACK_DEPTH 256/' \"$$HDIR/FreeRTOSConfig.h\"",
    )
    native.genrule(
        name = "esp32c6_systimer_o",
        srcs = ["tests/esp32c6_systimer.c"],
        outs = ["esp32c6_systimer.o"],
        cmd = "set -euo pipefail; clang " + _RV32_CFLAGS + " " + _COMMON_C_FLAGS + " -c examples/freertos-rs/tests/esp32c6_systimer.c -o $@",
    )
    _parity_elfs("timer", "arm", ":timer_demo_nrf52840_guest_o", ":freertos_c_timers_nrf52840_a")
    _parity_elfs("timer", "rv32", ":timer_demo_esp32c6_guest_o", ":freertos_c_timers_riscv32_a", extra_rs_deps = [":esp32c6_systimer_o"])

    native.genrule(
        name = "freertos_kernel_event_groups_c",
        srcs = ["@freertos_kernel_v11_1_0//file"],
        outs = ["freertos_kernel_event_groups.c"],
        cmd = "set -euo pipefail; tar -xzOf $(location @freertos_kernel_v11_1_0//file) --wildcards '*/event_groups.c' > $@",
    )
    _c_kernel_archive("freertos_c_event_groups_nrf52840_a", "arm", extra_c = ":freertos_kernel_event_groups_c", extra_srcs = [":freertos_kernel_event_groups_c"])
    _c_kernel_archive("freertos_c_event_groups_riscv32_a", "rv32", extra_c = ":freertos_kernel_event_groups_c", extra_srcs = [":freertos_kernel_event_groups_c"])
    _parity_elfs("event_groups", "arm", ":event_groups_demo_nrf52840_guest_o", ":freertos_c_event_groups_nrf52840_a")
    _parity_elfs("event_groups", "rv32", ":event_groups_demo_esp32c6_guest_o", ":freertos_c_event_groups_riscv32_a")

    native.genrule(
        name = "notify_oracle_shim_nrf52840_o",
        srcs = ["//tests/fixtures/guest_apps/freertos_nrf52840:fixtures", "tests/notify_oracle_shim.c"],
        outs = ["notify_oracle_shim_nrf52840.o"],
        cmd = "set -euo pipefail; KSRC=tests/fixtures/guest_apps/freertos_nrf52840/vendor/FreeRTOS-Kernel; HDIR=tests/fixtures/guest_apps/freertos_nrf52840/harness; clang " + _ARM_CFLAGS + " " + _COMMON_C_FLAGS + " -I$$HDIR -I$$KSRC/include -I$$KSRC/portable/GCC/ARM_CM4F -c examples/freertos-rs/tests/notify_oracle_shim.c -o $@",
    )
    native.genrule(
        name = "notify_oracle_shim_esp32c6_o",
        srcs = ["//tests/fixtures/guest_apps/esp32c6_freertos_demo:fixtures", "//tests/fixtures/guest_apps/freertos_nrf52840:fixtures", "tests/notify_oracle_shim.c"],
        outs = ["notify_oracle_shim_esp32c6.o"],
        cmd = "set -euo pipefail; KSRC=tests/fixtures/guest_apps/freertos_nrf52840/vendor/FreeRTOS-Kernel; HDIR=tests/fixtures/guest_apps/esp32c6_freertos_demo/harness; clang " + _RV32_CFLAGS + " " + _COMMON_C_FLAGS + " -I$$HDIR -I$$KSRC/include -c examples/freertos-rs/tests/notify_oracle_shim.c -o $@",
    )
    _parity_elfs("notify", "arm", ":notify_demo_nrf52840_guest_o", "//tests/fixtures/guest_apps/freertos_nrf52840_3node_relay:freertos_c_a", c_extra_deps = [":notify_oracle_shim_nrf52840_o"])
    _parity_elfs("notify", "rv32", ":notify_demo_esp32c6_guest_o", ":freertos_c_riscv32_a", c_extra_deps = [":notify_oracle_shim_esp32c6_o"])

    _c_kernel_archive(
        "freertos_c_heap_nrf52840_a",
        "arm",
        config_sed = "grep -v configUSE_MALLOC_FAILED_HOOK \"$$HDIR/FreeRTOSConfig.h\" | sed 's/#endif/#define configUSE_MALLOC_FAILED_HOOK 1\\n#endif/'",
    )
    _c_kernel_archive(
        "freertos_c_heap_riscv32_a",
        "rv32",
        config_sed = "grep -v configUSE_MALLOC_FAILED_HOOK \"$$HDIR/FreeRTOSConfig.h\" | sed 's/#endif/#define configUSE_MALLOC_FAILED_HOOK 1\\n#endif/'",
    )
    _parity_elfs("heap", "arm", ":heap_demo_nrf52840_guest_o", ":freertos_c_heap_nrf52840_a")
    _parity_elfs("heap", "rv32", ":heap_demo_esp32c6_guest_o", ":freertos_c_heap_riscv32_a")

    _c_kernel_archive(
        "freertos_c_task_nrf52840_a",
        "arm",
        extra_srcs = ["tests/task_oracle_shim.c"],
        shim_c = ["tests/task_oracle_shim.c"],
        config_sed = "sed 's/#define INCLUDE_vTaskDelay 1/#define INCLUDE_vTaskDelay 1\\n#define INCLUDE_vTaskDelayUntil 1\\n#define configSUPPORT_STATIC_ALLOCATION 1/' \"$$HDIR/FreeRTOSConfig.h\"",
    )
    _c_kernel_archive(
        "freertos_c_task_riscv32_a",
        "rv32",
        extra_srcs = ["tests/esp32c6_systimer.c", "tests/task_oracle_shim.c"],
        shim_c = ["tests/esp32c6_systimer.c", "tests/task_oracle_shim.c"],
        config_sed = "sed 's/#define INCLUDE_vTaskDelay 1/#define INCLUDE_vTaskDelay 1\\n#define INCLUDE_vTaskDelayUntil 1\\n#define configSUPPORT_STATIC_ALLOCATION 1/' \"$$HDIR/FreeRTOSConfig.h\"",
    )
    _parity_elfs("task", "arm", ":task_demo_nrf52840_guest_o", ":freertos_c_task_nrf52840_a")
    _parity_elfs("task", "rv32", ":task_demo_esp32c6_guest_o", ":freertos_c_task_riscv32_a", extra_rs_deps = [":esp32c6_systimer_o"])
