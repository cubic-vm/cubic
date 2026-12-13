.. _use a proxy:

Use a Proxy for Downloads
=========================

If your network reaches the internet only through a proxy, set the
``HTTPS_PROXY`` environment variable and Cubic downloads images through it.

On Linux and macOS:

.. code-block::

    $ export HTTPS_PROXY=http://proxy.example.com:3128

On Windows in PowerShell:

.. code-block::

    > $env:HTTPS_PROXY = "http://proxy.example.com:3128"

Set the variable even when your system settings already name a proxy, because
Cubic takes the proxy from the variable.

If your proxy needs a login, add the user name and the password to the URL:

.. code-block::

    $ export HTTPS_PROXY=http://user:password@proxy.example.com:3128

If your proxy inspects HTTPS traffic with its own certificate authority,
install that certificate authority on your host. Cubic trusts the same
certificates as your operating system.

:ref:`env vars` lists all proxy and certificate variables.
