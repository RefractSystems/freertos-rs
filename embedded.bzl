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
    args.add("--crate-name=" + ctx.attr.crate_name)
    args.add("--crate-type=" + ctx.attr.crate_type)
    args.add("--edition=2024")
    args.add("--target=" + tc.target_flag_value)
    args.add("--sysroot=" + tc.sysroot)
    for p in tc.rust_std_paths.to_list():
        args.add("-L", p)
    extra_inputs = []
    for dep_target, dep_name in ctx.attr.externs.items():
        dep_files = dep_target.files.to_list()
        if len(dep_files) != 1:
            fail("extern target %s must produce exactly 1 file" % dep_target.label)
        args.add("--extern=" + dep_name + "=" + dep_files[0].path)
        extra_inputs.append(dep_files[0])
    args.add("-D", "warnings")
    args.add("--cfg", "freertos_rs_panic_handler")
    if tc.target_flag_value.startswith("thumbv8m"):
        args.add("--cfg", "freertos_rs_cm33")
    elif tc.target_flag_value.startswith("thumbv6m"):
        args.add("--cfg", "freertos_rs_cm0p")
    args.add("-C", "panic=abort")
    args.add("-C", "opt-level=z")
    args.add("-o", out)

    ctx.actions.run(
        executable = tc.rustc,
        arguments = [args],
        inputs = depset(ctx.files.srcs + extra_inputs, transitive = [tc.all_files]),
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
        "crate_name": attr.string(default = "freertos_rs"),
        "crate_type": attr.string(default = "staticlib"),
        "externs": attr.label_keyed_string_dict(allow_files = True, default = {}),
    },
    toolchains = ["@rules_rust//rust:toolchain_type"],
)
