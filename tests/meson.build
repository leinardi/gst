# The engine self-test runs the engines the Flatpak modules installed in libexecdir, so it is
# registered only when the build has them: the Devel manifest sets engine_selftest. A host build does
# not register a test that could only skip.
if get_option('engine_selftest')
    test(
        'engine-selftest',
        find_program('engine-selftest.sh'),
        args: [get_option('prefix') / get_option('libexecdir')],
        # CAUTES_ENGINE_SELFTEST_STRICT comes from the environment of the test run: the Devel
        # manifest sets it in its test-args.
        # Above the script's own limits (300 s an engine, up to four engines and cautes-ramtest on
        # x86-64), so a slow engine fails with the script's message rather than meson's timeout.
        timeout: 1800,
        is_parallel: false,
    )
endif
