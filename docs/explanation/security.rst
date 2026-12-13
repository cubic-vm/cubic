.. _security:

Security
========

This page explains how Cubic protects your host and your VM instances, and
what to keep in mind when you use it.

Separation by QEMU
------------------

A VM instance is a QEMU virtual machine, with hardware acceleration where your
host offers it. Cubic relies on QEMU to keep the guest separate from your host,
and gives the guest only a small set of virtio devices, see :ref:`the machine`.
With ``--isolate`` the guest is also kept off the network, see
:ref:`first isolation`.

.. _no privileged service:

Runs as Your User
-----------------

Cubic needs no background service and no extra privileges. A ``cubic`` command
starts or stops a VM instance and then exits. A running VM instance consists of
QEMU and a small Cubic process that manages it, and both run under your own user
account. A VM instance therefore has no more rights on your host than you do.

.. _ssh access:

Minimal Exposure
----------------

A running VM instance opens just one port on your host. It is the SSH port,
which listens on localhost and accepts only connections that present the key
of the VM instance. Each VM instance gets its own key and its account has no
password, so there is nothing to guess. Any further port comes from a forward
you set up yourself, and it stays on localhost too unless you choose another
address.

Cubic also pins the host key of the guest before the first boot, so every
connection, even the first one, is checked. If the key ever changes, Cubic
stops and asks you. Accept the new key only when you know why it changed, for
example because you recreated the guest.

.. _verified images:

Verified Distribution Images
----------------------------

Cubic uses only the official images of each distribution and checks every
download against the checksum the distribution publishes. A corrupted or altered
image is rejected. Downloads use HTTPS with TLS 1.3 or newer and never fall
back to plain HTTP. Both downloads and SSH connections use a post-quantum key
exchange where the other side supports it.

Keep in Mind
------------

* A port forwarded with ``0.0.0.0`` or a public address of your host is
  reachable from your network. Use it only for a service that is meant to be
  public, see :ref:`port forward`.
* Disk images and SSH keys are plain files in your data directory. Use disk
  encryption on the host if they must stay private when the computer or a
  backup leaves your hands.

Security Issues
---------------

If you believe you have found a security problem in Cubic, please report it
privately as described in the `security policy
<https://github.com/cubic-vm/cubic/blob/main/SECURITY.md>`_.
