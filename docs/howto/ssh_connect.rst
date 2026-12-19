.. _ssh connect:

Use the Host SSH Client
=======================

Cubic keeps an ``ssh_config`` file in the folder of every VM instance and
updates it whenever the VM instance changes. This lets ``ssh``, ``scp`` and
``rsync`` on your host connect to the guest directly. The config uses the key
that Cubic created for the VM instance, so your own public key stays on your
host.

Connect
-------

The ``SSH`` line of ``cubic show --all`` gives you a ready-made command that
uses this file:

.. code-block::

    $ cubic show --all demo
    ...
    SSH:          ssh -F "/home/alice/.local/share/cubic/machines/demo/ssh_config" demo

Copy the command into your terminal to connect. ``scp`` and ``rsync`` work with
the same file:

.. code-block::

    $ ssh -F ~/.local/share/cubic/machines/demo/ssh_config demo
    alice@demo:~$ exit
    $ scp -F ~/.local/share/cubic/machines/demo/ssh_config notes.txt demo:
    $ rsync -a -e "ssh -F ~/.local/share/cubic/machines/demo/ssh_config" ./src/ demo:src/

Please make sure the VM instance is running, because the SSH client cannot start
it for you. This command starts it and waits until it accepts connections:

.. code-block::

    $ cubic start -w demo
    Started demo

The paths on this page are those of a Linux host. You can find the folder for
your platform in :ref:`file locations`.

Connect by Name
---------------

With one small addition to your ``~/.ssh/config``, you can reach every VM
instance by its name and leave out the ``-F`` option. Other tools that read
``~/.ssh/config`` will then find your VM instances as well.

Add these two lines at the end of ``~/.ssh/config``:

.. code-block::

    Match all
    Include ~/.local/share/cubic/machines/*/ssh_config

This ``Include`` line is the one for Linux. On other platforms, please use the
matching line from the table below:

.. list-table::
   :header-rows: 1
   :widths: 20 80

   * - Platform
     - Include line
   * - Linux
     - ``Include ~/.local/share/cubic/machines/*/ssh_config``
   * - Snap
     - ``Include ~/snap/cubic/common/cubic/machines/*/ssh_config``
   * - macOS
     - ``Include ~/Library/cubic/machines/*/ssh_config``
   * - Windows
     - ``Include ~/AppData/Local/cubic/machines/*/ssh_config``

The ``*`` matches every VM instance, so new ones are picked up automatically.
The ``Match all`` line matters because it ends any ``Host`` block above it.
Without it, the ``Include`` would only apply to that last block. Cubic never
changes ``~/.ssh/config`` itself.

After that, the name of the VM instance is all you need:

.. code-block::

    $ ssh demo
    $ scp notes.txt demo:
    $ rsync -a ./src/ demo:src/

Since the ``Include`` sits at the end, your own entries take precedence. This
also applies to a ``Host *`` block, so a ``User`` set there is used for your VM
instances too. If you already have a ``Host demo`` entry of your own, you can
still reach the VM instance as ``demo.cubic``. Every VM instance answers to its
name with a ``.cubic`` suffix.

Related
-------

* :ref:`copy files` with ``cubic cp`` instead
* :ref:`port forward` to reach other services in the guest
* :ref:`file locations` of the files of a VM instance
* :ref:`console login` reaches a guest whose SSH server stopped working
