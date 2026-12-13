.. _use a proxy:

Use a Proxy for Downloads
=========================

On macOS and Windows, Cubic downloads images through the proxy entered in the
system settings. On Linux, and for a proxy set by an automatic configuration
script, set the ``HTTPS_PROXY`` environment variable instead. The variable also
takes precedence over the system settings.

On Linux and macOS:

.. code-block::

    $ export HTTPS_PROXY=http://proxy.example.com:3128

On Windows in PowerShell:

.. code-block::

    > $env:HTTPS_PROXY = "http://proxy.example.com:3128"

If your proxy needs a login, add the user name and the password to the URL:

.. code-block::

    $ export HTTPS_PROXY=http://user:password@proxy.example.com:3128

If your proxy inspects HTTPS traffic with its own certificate authority,
install that certificate authority on your host. Cubic trusts the same
certificates as your operating system.

:ref:`env vars` lists all proxy and certificate variables.
