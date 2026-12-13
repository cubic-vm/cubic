.. _qemu detection:

.. _the machine:

QEMU
====

This page explains how Cubic finds QEMU and its firmware, and what kind of
virtual machine it builds with them.

Finding QEMU and the Firmware
-----------------------------

Cubic needs QEMU and the UEFI firmware that boots a guest. It finds both on its
own when they are installed through the usual package manager of the platform.
:ref:`Install Cubic` lists the packages.

When Cubic picks the wrong install or none at all, ``cubic log`` shows where it
searched. These environment variables then point it to the right place:

* ``CUBIC_QEMU_DIR`` names the directory that holds the QEMU programs.
* ``CUBIC_QEMU_FW_AMD64`` and ``CUBIC_QEMU_FW_ARM64`` name the firmware file.

The Virtual Machine
-------------------

Cubic gives each VM instance only the devices below.

.. list-table::
   :header-rows: 1
   :widths: 35 65

   * - Device
     - Purpose
   * - Network
     - Network interface of the guest. See :ref:`networking`.
   * - Disk
     - Disk image of the VM instance, in ``qcow2`` format.
   * - Settings disk
     - Settings the guest reads on its first boot, such as the user account.
   * - Random number generator
     - Lets the guest generate random numbers quickly, for example for SSH keys.
   * - Memory balloon
     - Returns unused guest memory to the host.
   * - Serial console
     - Unix domain socket that ``cubic console`` attaches to.

There is no display. A VM instance is reached over SSH or the serial console.

.. _hardware acceleration:

Hardware Acceleration
---------------------

Cubic uses hardware acceleration when the host supports it and falls back to
software emulation otherwise. A guest with a different architecture than the
host is always emulated.

Disk and Memory
---------------

A VM instance uses only the host resources it needs. The disk image grows as
the guest writes and shrinks again when the guest frees space. Memory the guest
no longer uses goes back to the host on its own. The default disk size of
100 GiB is therefore an upper limit rather than space taken up front.

Related
-------

* :ref:`env vars` for the variables named here
* :ref:`values` for the default sizes
* :ref:`networking` for the network device and its forwards
