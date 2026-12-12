# Blueprint: list outputs explicitly so ninja knows when every .ui exists
# (output: '.' can race the gresource step).
blueprint_files = [
    'ui/cooling-card.blp',
    'ui/cpu-chooser.blp',
    'ui/cpu-map.blp',
    'ui/derived-power-dialog.blp',
    'ui/errors-section.blp',
    'ui/events-section.blp',
    'ui/result-sections.blp',
    'ui/graph-card.blp',
    'ui/hardware-view.blp',
    'ui/history-view.blp',
    'ui/interrupted-card.blp',
    'ui/memory-card.blp',
    'ui/package-card.blp',
    'ui/preferences-dialog.blp',
    'ui/quick-check-card.blp',
    'ui/run-view.blp',
    'ui/sensors-view.blp',
    'ui/result-page.blp',
    'ui/sequence-page.blp',
    'ui/setup-page.blp',
    'ui/share-dialog.blp',
    'ui/shortcuts-dialog.blp',
    'ui/test-view.blp',
    'ui/window.blp',
]

ui_files = []
foreach blp : blueprint_files
    ui_files += fs.replace_suffix(fs.name(blp), '.ui')
endforeach

blueprints = custom_target(
    'blueprints',
    input: files(blueprint_files),
    output: ui_files,
    command: [
        blueprint_compiler,
        'batch-compile',
        '@OUTDIR@',
        '@CURRENT_SOURCE_DIR@/ui',
        '@INPUT@',
    ],
)

# The merged metainfo, bundled as metainfo.xml for AdwAboutDialog::from_appdata().
metainfo_resource = custom_target(
    'metainfo-resource',
    input: metainfo_file,
    output: 'metainfo.xml',
    command: ['cp', '@INPUT@', '@OUTPUT@'],
)

resources = gnome.compile_resources(
    'resources',
    'resources.gresource.xml',
    gresource_bundle: true,
    source_dir: [meson.current_build_dir(), meson.current_source_dir()],
    dependencies: [blueprints, metainfo_resource],
    install: true,
    install_dir: pkgdatadir,
)
