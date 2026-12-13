.. _design:

Design
======

This page explains the main design decisions behind Cubic and what they mean
in practice.

Official Images
---------------

Cubic boots the official image of each distribution and leaves the image
unchanged. Provisioning on the first boot is limited to the basics, such as the
user account, its SSH key and the host name. Cubic installs no software of its
own.

Cubic reaches the guest over SSH, and standard tools such as ``ssh``, ``scp``
and ``rsync`` work the same way.

Explicit Sharing
----------------

Cubic connects the host and the guest only where the user asks for it:

* **Files** are copied in and out of the guest with ``cubic cp``.
* **Ports** are forwarded with ``--port`` and listen on localhost by default.

Runs as the User
----------------

Cubic and its VM instances run with the rights of the user who starts them. No
system service and no root access are needed. Each user therefore has their own
VM instances, and none of them starts at boot.

Each persistent VM instance lives in its own directory with a full copy of its
disk, so it never depends on the image cache.

Built on QEMU
-------------

Cubic runs each VM instance with standard QEMU. It works the same on Linux,
macOS and Windows.
