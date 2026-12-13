.. _networking:

Networking
==========

This page explains how a VM instance reaches the network and how the host
reaches a VM instance.

User Mode Networking
--------------------

Each VM instance gets its network from QEMU user mode networking. It needs no
extra rights, leaves the network settings of the host as they are and works the
same on Linux, macOS and Windows. The guest reaches the internet without any
setup.

The guest receives these addresses by DHCP:

.. list-table::
   :header-rows: 1
   :widths: 30 70

   * - Address
     - Role
   * - ``10.0.2.15``
     - The guest itself.
   * - ``10.0.2.2``
     - Gateway, which also reaches the host.
   * - ``10.0.2.3``
     - DNS server, answered with the DNS settings of the host.

Every VM instance has its own private network with these same addresses.

Reaching the Guest
------------------

To reach a service inside the guest from the host, forward a port with
``--port``, as :ref:`port forward` shows. A forward listens on localhost unless
another address is given.

Cubic also forwards one port by itself, the SSH port that its commands use.

Isolation
---------

``--isolate`` cuts a VM instance off from the internet, the local network and
the host. Port forwards keep working, so ``cubic sh``, ``cubic exec`` and
``cubic cp`` stay available. ``cubic modify --isolate`` and ``--no-isolate``
change the setting, and it applies on the next start. :ref:`first isolation`
walks through an example.

Ping
----

Ping inside a guest works only where the host allows it for normal users, so it
is a poor test of the connection. A request such as
``curl -sS https://example.com`` gives a clearer answer.

Related
-------

* :ref:`port forward` to reach a service inside a guest
* :ref:`first isolation` for a VM instance without network access
* :ref:`security` for the address a forward listens on
