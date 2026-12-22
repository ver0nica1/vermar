// La conversación con Vermar: una línea JSON por mensaje, por la salida y la
// entrada estándar del proceso.

const write = process.stdout.write.bind(process.stdout);

function send(message) {
  write(JSON.stringify(message) + "\n");
}

let nextRequest = 1;
const waiting = new Map();

/** Le pide algo a Vermar (el texto seleccionado, confirmar…) y espera la respuesta. */
function request(what, data = {}) {
  const id = nextRequest++;
  return new Promise((resolve, reject) => {
    waiting.set(id, { resolve, reject });
    send({ t: "request", id, what, ...data });
  });
}

function reply(message) {
  const wait = waiting.get(message.id);
  if (!wait) return;
  waiting.delete(message.id);
  if (message.error) wait.reject(new Error(message.error));
  else wait.resolve(message.value);
}

module.exports = { send, request, reply };
