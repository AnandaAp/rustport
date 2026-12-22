document
  .getElementById("sold-out-toggle")
  .addEventListener("click", function () {
    document.querySelectorAll(".menu li.sold-out").forEach(function (item) {
      item.hidden = !item.hidden;
    });
  });
