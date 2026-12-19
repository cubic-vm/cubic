.. _temporary vm:

Run a Throwaway VM
==================

``cubic run --rm`` creates a VM instance, opens a shell in it and deletes the
whole VM instance when you leave the shell. It is the quick way to try a command
in a clean guest without anything left on your host afterwards.

Start One
---------

.. code-block::

    $ cubic run --rm --image ubuntu
    info: Using name 'grumpy-dragon' and image ubuntu:26.04
    alice@grumpy-dragon:~$ python3 --version
    Python 3.14.4
    alice@grumpy-dragon:~$ exit
    logout

Cubic picks the name and prints it, so there is nothing to invent. A given name
still works, as in ``cubic run --rm scratch --image ubuntu``.

The VM instance is gone once the shell closes. ``cubic instances`` no longer
lists it:

.. code-block::

    $ cubic instances
    Name   OS   Arch   vCPUs   Memory   Disk   State

Cubic deletes the VM instance whenever the session ends, so a dropped connection
or a crash of the guest cleans up as well.

Fast and Small
--------------

The disk of a throwaway VM instance is a thin overlay on the cached image rather
than a full copy, so it is created at once and stores only what the guest
writes. This makes ``--rm`` cheap to run again and again.

Combine with Isolation
----------------------

``--isolate`` keeps the guest off the network, which pairs well with a throwaway
VM instance for code you do not trust. It runs in a clean guest, reaches nothing,
and leaves nothing behind:

.. code-block::

    $ cubic run --rm --isolate --image ubuntu

See :ref:`first isolation` for what isolation covers.

Only ``cubic run``
------------------

``--rm`` belongs to ``cubic run``, which owns the shell session from start to
finish. ``cubic create``, ``cubic start`` and ``cubic sh`` have no ``--rm``,
because they do not know when you are done with the VM instance. Delete a VM
instance you started that way with ``cubic delete``.

Related
-------

* :ref:`create vm` for a VM instance that stays
* :ref:`first isolation` to cut a VM instance off the network
* :ref:`exec command` to run a single command without a shell
