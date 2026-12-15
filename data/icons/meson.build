# The Devel build installs the striped icon under the .Devel application id.
icon_source = profile == 'Devel' ? '@0@.Devel.svg'.format(base_id) : '@0@.svg'.format(
    base_id,
)

install_data(
    icon_source,
    install_dir: iconsdir / 'hicolor' / 'scalable' / 'apps',
    rename: '@0@.svg'.format(application_id),
)

install_data(
    '@0@-symbolic.svg'.format(base_id),
    install_dir: iconsdir / 'hicolor' / 'symbolic' / 'apps',
    rename: '@0@-symbolic.svg'.format(application_id),
)

# The tray icon's shapes (src/tray_model.rs, TrayIcon), under the application id, so that Flatpak
# exports them to the host's tray.
foreach state : [
    'idle',
    'running',
    'error',
    'finished',
    'stopped',
    'aborted',
    'interrupted',
]
    install_data(
        '@0@-tray-@1@-symbolic.svg'.format(base_id, state),
        install_dir: iconsdir / 'hicolor' / 'symbolic' / 'apps',
        rename: '@0@-tray-@1@-symbolic.svg'.format(application_id, state),
    )
endforeach
