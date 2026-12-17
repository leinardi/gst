subdir('icons')

# Metainfo: substitute the app id, then merge translations.
metainfo_conf = configuration_data()
metainfo_conf.set('app-id', application_id)
metainfo_conf.set('gettext-package', gettext_package)
metainfo_file = i18n.merge_file(
    input: configure_file(
        input: '@0@.metainfo.xml.in.in'.format(base_id),
        output: '@BASENAME@',
        configuration: metainfo_conf,
    ),
    output: '@0@.metainfo.xml'.format(application_id),
    po_dir: podir,
    install: true,
    install_dir: datadir / 'metainfo',
)

# After the metainfo: the resources bundle it for the About dialog.
subdir('resources')

# Desktop file: substitute the app id, then merge translations.
desktop_conf = configuration_data()
desktop_conf.set('app-id', application_id)
desktop_conf.set('bin', meson.project_name())
desktop_file = i18n.merge_file(
    input: configure_file(
        input: '@0@.desktop.in.in'.format(base_id),
        output: '@BASENAME@',
        configuration: desktop_conf,
    ),
    output: '@0@.desktop'.format(application_id),
    type: 'desktop',
    po_dir: podir,
    install: true,
    install_dir: datadir / 'applications',
)
# The D-Bus service: the desktop file is D-Bus activatable, so that a notification's button can
# start Cautes for its action (src/notify.rs).
service_conf = configuration_data()
service_conf.set('app-id', application_id)
service_conf.set('bin', meson.project_name())
service_conf.set('bindir', prefix / get_option('bindir'))
configure_file(
    input: '@0@.service.in'.format(base_id),
    output: '@0@.service'.format(application_id),
    configuration: service_conf,
    install: true,
    install_dir: datadir / 'dbus-1' / 'services',
)

test(
    'validate-metainfo',
    appstreamcli,
    args: ['validate', '--strict', '--no-net', '--explain', metainfo_file],
    suite: ['lint'],
)

test(
    'validate-desktop',
    desktop_file_validate,
    args: [desktop_file],
    suite: ['lint'],
)

# Settings schema: both the id and the dconf path derive from the application id, so Devel and
# stable builds keep separate settings. dconf stores values by path, not by schema id: two schemas
# with different ids but the same path share every value.
gschema_conf = configuration_data()
gschema_conf.set('app-id', application_id)
gschema_conf.set('app-path', '/' + application_id.replace('.', '/') + '/')
gschema_conf.set('gettext-package', gettext_package)
gschema_file = configure_file(
    input: '@0@.gschema.xml.in'.format(base_id),
    output: '@0@.gschema.xml'.format(application_id),
    configuration: gschema_conf,
    install: true,
    install_dir: datadir / 'glib-2.0' / 'schemas',
)
# Compile the configured schema in the build dir so the app runs uninstalled under `meson devenv`.
# (gnome.compile_schemas() would compile the source dir, which only holds the .in template.)
custom_target(
    'gschemas-compiled',
    input: gschema_file,
    output: 'gschemas.compiled',
    command: [
        glib_compile_schemas,
        '--strict',
        '--targetdir',
        '@OUTDIR@',
        '@OUTDIR@',
    ],
    build_by_default: true,
)
test(
    'validate-schema',
    glib_compile_schemas,
    args: ['--strict', '--dry-run', meson.current_build_dir()],
    suite: ['lint'],
)

devenv = environment()
devenv.set('GSETTINGS_SCHEMA_DIR', meson.current_build_dir())
meson.add_devenv(devenv)

# The recordings of the demo machines A to E (src/demo/), for the Devel profile only: the stable
# build carries none of them (scripts/check-flatpak-app.sh checks it).
if get_option('profile') == 'development'
    foreach recording : [
        'captures/desktop-5950x',
        'captures/laptop-13700h',
        'captures/laptop-6600u',
        'built/workstation',
        'built/virtual-machine',
    ]
        install_subdir(
            meson.project_source_root() / 'machine' / 'tests' / 'testdata' / recording,
            install_dir: pkgdatadir / 'demo' / fs.parent(recording),
        )
    endforeach
endif
