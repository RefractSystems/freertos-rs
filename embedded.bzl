"""Hermetic bare-metal staticlib rule using rules_rust's precompiled embedded std."""

def _platform_transition_impl(_settings, attr):
    return {"//command_line_option:platforms": str(attr.target_platform)}

_platform_transition = transition(
    implementation = _platform_transition_impl,
    inputs = [],
    outputs = ["//command_line_option:platforms"],
)

def _bare_staticlib_impl(ctx):
    tc = ctx.toolchains["@rules_rust//rust:toolchain_type"]
    out = ctx.actions.declare_file(ctx.attr.out_name)
    args = ctx.actions.args()
    args.add(ctx.file.root_src)
    args.add("--crate-name=freertos_rs")
    args.add("--crate-type=staticlib")
    args.add("--edition=2024")
    args.add("--target=" + tc.target_flag_value)
    args.add("--sysroot=" + tc.sysroot)
    for p in tc.rust_std_paths.to_list():
        args.add("-L", p)
    args.add("-D", "warnings")
    args.add("--cfg", "freertos_rs_panic_handler")
    args.add("-C", "panic=abort")
    args.add("-C", "opt-level=z")
    args.add("-o", out)

    ctx.actions.run(
        executable = tc.rustc,
        arguments = [args],
        inputs = depset(ctx.files.srcs, transitive = [tc.all_files]),
        outputs = [out],
        mnemonic = "RustBareStaticlib",
        progress_message = "Building bare-metal %s (%s)" % (out.short_path, tc.target_flag_value),
    )
    return [DefaultInfo(files = depset([out]))]

embedded_staticlib = rule(
    implementation = _bare_staticlib_impl,
    cfg = _platform_transition,
    attrs = {
        "root_src": attr.label(allow_single_file = True, mandatory = True),
        "srcs": attr.label_list(allow_files = True, mandatory = True),
        "target_platform": attr.label(mandatory = True),
        "out_name": attr.string(mandatory = True),
    },
    toolchains = ["@rules_rust//rust:toolchain_type"],
)
