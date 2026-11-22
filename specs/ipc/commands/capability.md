# capability_get

The login and workspace windows can request the local capability snapshot. The output contains `operations`, with one descriptor per catalog entry and an `enabled` boolean.

A registered operation is enabled when it is wired and either uses a fake adapter or has confirmed evidence. Unknown and unwired operations are disabled. Invalid catalogs prevent startup. Other windows receive `permission_denied`.
